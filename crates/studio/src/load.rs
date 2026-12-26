//! Makes a player from a song, and renders one from start to end.

use std::sync::Arc;

use tern_session::{
    FACTORY, Target,
    synth::{self, Synth},
};
use tern_song::{File, Id, Instrument, TempoMap, compile};

use crate::{
    player::Player,
    track::{Silence, Strip},
};

/// Before the name of a built-in preset, in place of a stored patch's key.
const BUILT_IN: &str = "factory/";
/// The longest the last note may ring on after the song.
const LONGEST_TAIL_SECONDS: f32 = 30.0;
/// Quieter than this is silence: -100 dB.
const SILENT: f32 = 0.00001;

pub struct Loaded {
    pub player: Player,
    /// Each track's synth, as those who change its sound have it.
    pub synths: Vec<(Id, Arc<Synth>)>,
    /// What will not sound as it should.
    pub warnings: Vec<String>,
}

fn patch(file: &File, key: &str) -> Option<String> {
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
    open(file, rate, false)
}

/// As `load`. With `elsewhere`, imported tables are left for the host to build (`Extras`).
pub fn open(file: &File, rate: f32, elsewhere: bool) -> Loaded {
    let song = &file.song;
    let mut player = Player::new(rate, TempoMap::new(&song.tempo));
    let cycle = song.cycle.filter(|c| c.on);
    player.set_cycle(cycle.map(|c| (c.start, c.end)));
    if let Some(meter) = song.meter.first() {
        player.set_meter(meter.beats, meter.unit);
    }
    let (synths, warnings) = add(&mut player, file, rate, elsewhere);
    Loaded {
        player,
        synths,
        warnings,
    }
}

/// Adds a file's tracks to a player, which must have the same `rate`. Returns their synths and
/// what will not sound as it should, as in `Loaded`. `elsewhere` is as in `open`.
pub fn add(
    player: &mut Player,
    file: &File,
    rate: f32,
    elsewhere: bool,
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
            Instrument::Tern { patch: key } => {
                let (synth, mut audio) = synth::seeded(track.id.into());
                if let Some(extras) = synth.extras().filter(|_| elsewhere) {
                    extras.build_elsewhere();
                }
                let found = match patch(file, key) {
                    Some(text) => synth.load(&text),
                    None => Err(format!("there is no patch \"{key}\"")),
                };
                let found = found.unwrap_or_else(|e| vec![e]);
                warnings.extend(found.iter().map(|w| format!("{}: {w}", track.name)));
                audio.prepare(rate);
                player.add_track(track.id, Box::new(audio), strip);
                synths.push((track.id, synth));
            }
            Instrument::Unknown(_) => player.add_track(track.id, Box::new(Silence), strip),
        }
        player.swap_notes(track.id, compile(track));
    }
    (synths, warnings)
}

/// The whole song once, whatever its loop, and then what still rings. Returns the left and right
/// channels, and the warnings.
pub fn render(file: &File, rate: f32, block: usize) -> ([Vec<f32>; 2], Vec<String>) {
    let mut loaded = load(file, rate);
    let player = &mut loaded.player;
    player.set_cycle(None);
    let clips = file.song.tracks.iter().flat_map(|t| &t.clips);
    let last = clips.map(tern_song::Clip::end).max().unwrap_or(0);
    let length = TempoMap::new(&file.song.tempo).sample(last, rate.into()) as usize;
    let longest = length + (LONGEST_TAIL_SECONDS * rate) as usize;

    let (mut left, mut right) = (Vec::new(), Vec::new());
    player.play();
    while left.len() < longest && (left.len() < length || !player.asleep()) {
        let from = left.len();
        let to = (from + block.max(1)).min(longest);
        left.resize(to, 0.0);
        right.resize(to, 0.0);
        player.render(&mut left[from..], &mut right[from..]);
    }
    // The effects are given longer to finish than most need.
    let heard = |side: &[f32]| side.iter().rposition(|s| s.abs() > SILENT).map(|i| i + 1);
    let end = heard(&left).max(heard(&right)).unwrap_or(0).max(length);
    left.truncate(end);
    right.truncate(end);
    ([left, right], loaded.warnings)
}
