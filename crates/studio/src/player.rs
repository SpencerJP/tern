//! Keeps time and mixes the tracks.
//!
//! `render`, `play`, `stop`, `seek` and the setters are safe on the audio thread. What a setter
//! replaces, it returns, to be freed somewhere else. Adding and removing tracks allocates.

use tern_song::{Effect, File, Id, Moment, Played, TICKS, Target as Named, TempoMap};

use crate::{
    click::Click,
    lane::{Lane, Target},
    recording::Recording,
    track::{Clock, FRAMES, Source, Strip, Track, loudest},
};

pub struct Player {
    rate: f64,
    map: TempoMap,
    playing: bool,
    /// Samples from the start of the song.
    at: u64,
    /// In ticks, first and one past last.
    cycle: Option<(u32, u32)>,
    tracks: Vec<Track>,
    click: Click,
    /// Whether the metronome goes with the song.
    clicking: bool,
    /// Ticks in a beat, and beats in a bar.
    meter: (u32, u32),
    /// Samples to count in before the song moves: those gone by, and all of them.
    count: (u64, u64),
    /// The loudest the whole mix has been on each side since someone last asked.
    peaks: [f32; 2],
    lean: bool,
}

/// Borrows only what it needs, so that tracks can be changed meanwhile.
macro_rules! clock {
    ($player:expr) => {
        Clock {
            map: &$player.map,
            rate: $player.rate,
            playing: $player.playing,
            at: $player.at,
            cycle: $player.cycle.map(|(start, end)| {
                let sample = |tick| $player.map.sample(tick, $player.rate);
                (sample(start), sample(end))
            }),
        }
    };
}

impl Player {
    pub fn new(rate: f32, map: TempoMap) -> Self {
        Self {
            rate: rate.into(),
            map,
            playing: false,
            at: 0,
            cycle: None,
            tracks: Vec::new(),
            click: Click::new(rate),
            clicking: false,
            meter: (TICKS, 4),
            count: (0, 0),
            peaks: [0.0; 2],
            lean: false,
        }
    }

    /// Has the instruments do less work, for a thinner sound.
    pub fn set_lean(&mut self, lean: bool) {
        self.lean = lean;
        self.tracks.iter_mut().for_each(|t| t.set_lean(lean));
    }

    /// Has a track play a recording of itself, made as `Bounce::stem` does at this rate, until its
    /// notes, its automation or the tempo change, or `thaw`. False if it cannot now.
    pub fn freeze(&mut self, id: Id, recording: Recording) -> bool {
        let playing = self.playing;
        let track = self.tracks.iter_mut().find(|t| t.id == id);
        track.is_some_and(|t| t.freeze(recording, playing))
    }

    /// Has a track play its notes again. For when its sound changes, too.
    pub fn thaw(&mut self, id: Id) {
        if let Some(track) = self.tracks.iter_mut().find(|t| t.id == id) {
            track.thaw();
        }
    }

    /// Call once a track's instrument has been given another sound altogether. The notes that should be
    /// sounding start again with it, as soon as it is ready.
    pub fn turn(&mut self, id: Id) {
        if let Some(track) = self.tracks.iter_mut().find(|t| t.id == id) {
            track.turn();
        }
    }

    /// Turns a track up or down past its volume, for comparing sounds.
    pub fn set_trim(&mut self, id: Id, db: f32) {
        if let Some(track) = self.tracks.iter_mut().find(|t| t.id == id) {
            track.set_trim(db);
        }
    }

    pub fn frozen(&self, id: Id) -> bool {
        self.tracks.iter().any(|t| t.id == id && t.frozen())
    }

    /// A recording that is no longer played, for freeing where there is time to. Ask until there
    /// is none.
    pub fn take_spent(&mut self) -> Option<Recording> {
        self.tracks.iter_mut().find_map(Track::take_spent)
    }

    pub fn add_track(&mut self, id: Id, instrument: Box<dyn Source>, strip: Strip) {
        let rate = self.rate as f32;
        self.tracks.push(Track::new(id, instrument, strip, rate));
        self.mix();
        if let Some(new) = self.tracks.last_mut() {
            new.mix_at_once();
            new.set_lean(self.lean);
        }
    }

    pub fn remove_track(&mut self, id: Id) -> Option<Track> {
        let index = self.tracks.iter().position(|t| t.id == id)?;
        let track = self.tracks.remove(index);
        self.mix();
        Some(track)
    }

    fn track(&mut self, id: Id) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    /// A key struck on a track whose instrument has no editor to take it, or with no velocity let
    /// go.
    pub fn key(&mut self, id: Id, note: u8, velocity: f32) {
        if let Some(track) = self.track(id) {
            track.key(note, velocity);
        }
    }

    /// Gives a track's instrument the settings that `file` has for it, as `Source::change`.
    pub fn change(&mut self, id: Id, file: &File) -> Vec<String> {
        let to = file.song.tracks.iter().find(|t| t.id == id);
        match (self.track(id), to) {
            (Some(track), Some(to)) => track.change(file, &to.instrument),
            _ => Vec::new(),
        }
    }

    /// Gives a track the effects that a song has for it, as `Chain::change`. Those that are new are not
    /// heard until `build_next` has made them.
    pub fn set_effects(&mut self, id: Id, effects: &[Effect]) -> Vec<String> {
        let track = self.track(id);
        track.map_or_else(Vec::new, |t| t.set_effects(effects))
    }

    /// Lanes as a track has them, and a warning for each that it cannot follow. It must have its effects.
    pub fn read_lanes(&self, id: Id, lanes: &[tern_song::Lane]) -> (Vec<Lane>, Vec<String>) {
        let track = self.tracks.iter().find(|t| t.id == id);
        let of = |effect: Id, name: &str| track?.effect_param(effect, name);
        let (mut found, mut warnings) = (Vec::new(), Vec::new());
        for lane in lanes {
            match (Lane::new(lane, of), &lane.target) {
                (Some(lane), _) => found.push(lane),
                (None, Named::Param { param } | Named::Effect { param, .. }) => {
                    warnings.push(format!("there is no knob \"{param}\" to automate"));
                }
                // The song has said so.
                _ => {}
            }
        }
        (found, warnings)
    }

    /// How many pieces of instruments and effects are still to be made.
    pub fn pending(&self) -> usize {
        self.tracks.iter().map(Track::pending).sum()
    }

    /// Makes one of them, as `Source::build_next`.
    pub fn build_next(&mut self) -> Option<Vec<String>> {
        self.tracks.iter_mut().find_map(Track::build_next)
    }

    /// False if there is no such track.
    pub fn set_strip(&mut self, id: Id, strip: Strip) -> bool {
        let Some(track) = self.tracks.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        // Moving a control by hand takes it from a lane, as in Live.
        if strip.gain_db != track.strip.gain_db {
            track.take_over(Target::Volume);
        }
        if strip.pan != track.strip.pan {
            track.take_over(Target::Pan);
        }
        track.strip = strip;
        self.mix();
        true
    }

    /// Fades a track out, whatever its volume. False if there is no such track.
    pub fn silence(&mut self, id: Id) -> bool {
        let Some(track) = self.tracks.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        (track.strip.mute, track.strip.solo) = (true, false);
        self.mix();
        true
    }

    /// Gives a track its automation. Returns the old, or this if there is no such track.
    pub fn swap_lanes(&mut self, id: Id, lanes: Vec<Lane>) -> Vec<Lane> {
        match self.tracks.iter_mut().find(|t| t.id == id) {
            Some(track) => track.swap_lanes(lanes),
            None => lanes,
        }
    }

    /// A track's automation, or none if there is no such track.
    pub fn lanes(&self, id: Id) -> &[Lane] {
        let track = self.tracks.iter().find(|t| t.id == id);
        track.map_or(&[], Track::lanes)
    }

    /// Lets someone move by hand what a lane moves, until `give_back` or `play`. False if none does.
    pub fn take_over(&mut self, id: Id, target: Target) -> bool {
        let track = self.tracks.iter_mut().find(|t| t.id == id);
        track.is_some_and(|t| t.take_over(target))
    }

    /// Has the lanes move everything again.
    pub fn give_back(&mut self) {
        self.tracks.iter_mut().for_each(Track::give_back);
    }

    /// The lanes that someone has taken over from.
    pub fn taken(&self) -> impl Iterator<Item = Id> + '_ {
        let lanes = self.tracks.iter().flat_map(Track::lanes);
        lanes.filter(|l| l.taken).map(|l| l.id)
    }

    /// One track's solo silences the others.
    fn mix(&mut self) {
        let solo = self.tracks.iter().any(|t| t.strip.solo);
        for track in &mut self.tracks {
            let strip = track.strip;
            track.mix(!strip.mute && (strip.solo || !solo));
        }
    }

    /// Gives a track its notes, by time as `tern_song::compile` makes them. Returns the old ones,
    /// or these if there is no such track.
    pub fn swap_notes(&mut self, id: Id, notes: Vec<Played>) -> Vec<Played> {
        let clock = clock!(self);
        match self.tracks.iter_mut().find(|t| t.id == id) {
            Some(track) => track.swap_notes(notes, &clock),
            None => notes,
        }
    }

    /// The playhead stays on its beat. Returns the old tempo.
    pub fn swap_tempo(&mut self, map: TempoMap) -> TempoMap {
        let ticks = self.moment().beats * f64::from(TICKS);
        // Rounded down, so that a note not yet started is not passed over.
        self.at = (map.seconds(ticks) * self.rate).floor() as u64;
        self.tracks.iter_mut().for_each(Track::thaw);
        std::mem::replace(&mut self.map, map)
    }

    /// The part to repeat, in ticks.
    pub fn set_cycle(&mut self, cycle: Option<(u32, u32)>) {
        self.cycle = cycle.filter(|(start, end)| start < end);
    }

    pub fn play(&mut self) {
        if !self.playing {
            self.playing = true;
            self.give_back();
            self.settle();
        }
    }

    /// As `play`, after this many bars of metronome.
    pub fn count_in(&mut self, bars: u32) {
        if !self.playing {
            let beats = f64::from(bars) * f64::from(self.meter.1);
            self.count = (0, (beats * self.beat_samples()).round() as u64);
            self.play();
        }
    }

    /// The length of a beat at the playhead's tempo.
    fn beat_samples(&self) -> f64 {
        let quarters = f64::from(self.meter.0) / f64::from(TICKS);
        quarters * 60.0 / self.moment().bpm * self.rate
    }

    /// Whether the metronome goes with the song. A count-in is always heard.
    pub fn set_metronome(&mut self, on: bool) {
        self.clicking = on;
    }

    /// `beats` in a bar, each of them one `unit`th of a whole note.
    pub fn set_meter(&mut self, beats: u32, unit: u32) {
        self.meter = ((TICKS * 4 / unit.max(1)).max(1), beats.max(1));
    }

    /// The playhead stays where it is.
    pub fn stop(&mut self) {
        self.playing = false;
        self.count = (0, 0);
        self.settle();
    }

    pub fn seek(&mut self, tick: u32) {
        self.at = self.map.sample(tick, self.rate);
        self.settle();
    }

    /// Has every track end what it started and look for its next note.
    fn settle(&mut self) {
        let clock = clock!(self);
        self.tracks.iter_mut().for_each(|t| t.seek(&clock));
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    /// Where the playhead is.
    pub fn moment(&self) -> Moment {
        self.map.moment(self.at, self.rate)
    }

    /// The playhead in quarter notes, below where it will start while it counts in.
    pub fn beats(&self) -> f64 {
        self.moment().beats - self.waiting()
    }

    /// How much of the count-in is left, in quarter notes.
    pub fn waiting(&self) -> f64 {
        let wait = self.count.1.saturating_sub(self.count.0) as f64;
        wait / self.rate * self.moment().bpm / 60.0
    }

    /// Tells how loud each track, and at last the whole mix as 0, has been on each side since the
    /// last call.
    pub fn take_peaks(&mut self, mut tell: impl FnMut(Id, [f32; 2])) {
        for track in &mut self.tracks {
            tell(track.id, track.take_peaks());
        }
        tell(0, std::mem::take(&mut self.peaks));
    }

    /// How many notes the song has started and not ended.
    pub fn sounding(&self) -> usize {
        self.tracks.iter().map(Track::sounding).sum()
    }

    /// Whether nothing can be heard until a note starts.
    pub fn asleep(&self) -> bool {
        self.sounding() == 0 && self.tracks.iter().all(Track::asleep)
    }

    /// Fills both channels, which can be of any length.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let total = left.len().min(right.len());
        let mut from = 0;
        while from < total {
            let mut frames = FRAMES.min(total - from);
            let (gone, all) = self.count;
            let counting = self.playing && gone < all;
            if counting {
                // The song starts on the sample after it.
                frames = frames.min(usize::try_from(all - gone).unwrap_or(FRAMES));
            }
            let (left, right) = (
                &mut left[from..from + frames],
                &mut right[from..from + frames],
            );
            let mut clock = clock!(self);
            // Keys can be played while it counts, so the instruments go on.
            clock.playing &= !counting;
            left.fill(0.0);
            right.fill(0.0);
            for track in &mut self.tracks {
                track.render(clock, frames);
            }
            for track in &mut self.tracks {
                track.finish(frames);
                for (out, side) in [(&mut *left, &track.left), (&mut *right, &track.right)] {
                    out.iter_mut().zip(side).for_each(|(o, s)| *o += s);
                }
            }
            let (beat, bar) = (u64::from(self.meter.0), u64::from(self.meter.1));
            if counting {
                let long = self.beat_samples();
                let sample = |k| (k as f64 * long).round() as u64;
                // One early, in case of rounding.
                let first = ((gone as f64 / long) as u64).saturating_sub(1);
                self.click
                    .mix([left, right], gone, first, bar, true, sample);
                self.count.0 += frames as u64;
            } else {
                let mut done = 0;
                while done < frames {
                    let at = clock.at;
                    let ticks = clock.map.moment(at, clock.rate).beats * f64::from(TICKS);
                    let first = (ticks as u64 / beat).saturating_sub(1);
                    let sample = |k: u64| {
                        let tick = u32::try_from(k * beat).unwrap_or(u32::MAX);
                        clock.map.sample(tick, clock.rate)
                    };
                    let on = clock.playing && self.clicking;
                    let mut next = clock;
                    let to = done + next.advance(frames - done).0;
                    let out = [&mut left[done..to], &mut right[done..to]];
                    self.click.mix(out, at, first, bar, on, sample);
                    clock = next;
                    done = to;
                }
            }
            self.at = clock.at;
            self.peaks = [loudest(self.peaks[0], left), loudest(self.peaks[1], right)];
            from += frames;
        }
    }
}
