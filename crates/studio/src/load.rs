//! Makes a player from a song, and renders one from start to end.

use std::sync::Arc;

use tern_session::{
    FACTORY, Target,
    synth::{self, Synth},
};
use tern_song::{File, Id, Instrument, TempoMap, compile};

use crate::{
    bounce::Bounce,
    drums::{Drums, Sounds},
    lane::Lane,
    player::Player,
    track::{Silence, Source, Strip},
};

/// Before the name of a built-in preset, in place of a stored patch's key.
const BUILT_IN: &str = "factory/";

pub struct Loaded {
    pub player: Player,
    /// Each track's synth, as those who change its sound have it.
    pub synths: Vec<(Id, Arc<Synth>)>,
    /// What will not sound as it should.
    pub warnings: Vec<String>,
}

pub(crate) fn patch(file: &File, key: &str) -> Option<String> {
    if let Some(name) = key.strip_prefix(BUILT_IN) {
        let mut presets = FACTORY.iter();
        return presets
            .find(|(n, _)| *n == name)
            .map(|(_, text)| (*text).into());
    }
    file.patches.get(key).map(ToString::to_string)
}

/// `file` must be settled, as it is when read by `File::parse`.
pub fn load(file: &File, rate: f32) -> Loaded {
    open(file, rate, false, &Arc::new(Sounds::new(rate)))
}

/// As `load`. With `elsewhere`, imported tables are left for the host to build (`Extras`).
/// `sounds` are the drum sounds, made for `rate`.
pub fn open(file: &File, rate: f32, elsewhere: bool, sounds: &Arc<Sounds>) -> Loaded {
    let song = &file.song;
    let mut player = Player::new(rate, TempoMap::new(&song.tempo));
    let cycle = song.cycle.filter(|c| c.on);
    player.set_cycle(cycle.map(|c| (c.start, c.end)));
    if let Some(meter) = song.meter.first() {
        player.set_meter(meter.beats, meter.unit);
    }
    let (synths, warnings) = add(&mut player, file, rate, elsewhere, sounds);
    Loaded {
        player,
        synths,
        warnings,
    }
}

/// Adds a file's tracks to a player, which must have the same `rate`. Returns their synths and
/// what will not sound as it should, as in `Loaded`. `elsewhere` and `sounds` are as in `open`.
/// The synths of drum pads are not among those returned.
pub fn add(
    player: &mut Player,
    file: &File,
    rate: f32,
    elsewhere: bool,
    sounds: &Arc<Sounds>,
) -> (Vec<(Id, Arc<Synth>)>, Vec<String>) {
    add_with(player, file, rate, elsewhere, sounds, false)
}

/// As `add`. With `later`, what an instrument makes in pieces is left to be made one at a time, with
/// `Player::build_next`: the synths of a whole kit take long enough to be heard as a gap.
pub(crate) fn add_with(
    player: &mut Player,
    file: &File,
    rate: f32,
    elsewhere: bool,
    sounds: &Arc<Sounds>,
    later: bool,
) -> (Vec<(Id, Arc<Synth>)>, Vec<String>) {
    let (mut synths, mut warnings) = (Vec::new(), Vec::new());
    for track in &file.song.tracks {
        let strip = Strip {
            gain_db: track.gain_db,
            pan: track.pan,
            mute: track.mute,
            solo: track.solo,
        };
        match &track.instrument {
            Instrument::Tern { patch: key, .. } => {
                let (synth, mut audio) = synth::seeded(track.id.into());
                if let Some(extras) = synth.extras().filter(|_| elsewhere) {
                    extras.build_elsewhere();
                }
                let found = match patch(file, key) {
                    Some(text) => synth.load(&text),
                    None => Err(format!("there is no patch \"{key}\"")),
                };
                let found = found.unwrap_or_else(|e| vec![e]);
                warnings.extend(found.iter().map(|w| format!("{}: {w}", track.title())));
                audio.prepare(rate);
                player.add_track(track.id, Box::new(audio), strip);
                synths.push((track.id, synth));
            }
            Instrument::Drums { pads } => {
                let (mut drums, mut found) =
                    Drums::new(file, track.id, pads, rate, Arc::clone(sounds));
                while !later && let Some(more) = drums.build_next() {
                    found.extend(more);
                }
                warnings.extend(found.iter().map(|w| format!("{}: {w}", track.title())));
                player.add_track(track.id, Box::new(drums), strip);
            }
            Instrument::Unknown(_) => player.add_track(track.id, Box::new(Silence), strip),
        }
        player.swap_notes(track.id, compile(track));
        let (lanes, more) = lanes(&track.lanes);
        warnings.extend(more.iter().map(|w| format!("{}: {w}", track.title())));
        player.swap_lanes(track.id, lanes);
    }
    (synths, warnings)
}

/// Lanes as the player has them, and a warning for each that it cannot follow.
pub fn lanes(lanes: &[tern_song::Lane]) -> (Vec<Lane>, Vec<String>) {
    let (mut found, mut warnings) = (Vec::new(), Vec::new());
    for lane in lanes {
        match (Lane::new(lane), &lane.target) {
            (Some(lane), _) => found.push(lane),
            (None, tern_song::Target::Param { param }) => {
                warnings.push(format!("there is no knob \"{param}\" to automate"));
            }
            // The song has said so.
            _ => {}
        }
    }
    (found, warnings)
}

/// The whole song once, whatever its loop, and then what still rings. Returns the left and right
/// channels, and the warnings.
pub fn render(file: &File, rate: f32, block: usize) -> ([Vec<f32>; 2], Vec<String>) {
    let mut bounce = Bounce::new(file, rate);
    let mut both = Vec::new();
    while bounce.step(block, &mut both) {}
    let (pairs, _) = both.as_chunks::<2>();
    let sides = [0, 1].map(|side| pairs.iter().map(|pair| pair[side]).collect());
    (sides, bounce.warnings)
}
