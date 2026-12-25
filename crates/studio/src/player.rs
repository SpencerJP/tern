//! Keeps time and mixes the tracks.
//!
//! `render`, `play`, `stop`, `seek` and the setters are safe on the audio thread. What a setter
//! replaces, it returns, to be freed somewhere else. Adding and removing tracks allocates.

use tern_song::{Id, Moment, Played, TICKS, TempoMap};

use crate::track::{Clock, FRAMES, Source, Strip, Track};

pub struct Player {
    rate: f64,
    map: TempoMap,
    playing: bool,
    /// Samples from the start of the song.
    at: u64,
    /// In ticks, first and one past last.
    cycle: Option<(u32, u32)>,
    tracks: Vec<Track>,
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
        }
    }

    pub fn add_track(&mut self, id: Id, instrument: Box<dyn Source>, strip: Strip) {
        let rate = self.rate as f32;
        self.tracks.push(Track::new(id, instrument, strip, rate));
        self.mix();
        if let Some(new) = self.tracks.last_mut() {
            new.mix_at_once();
        }
    }

    pub fn remove_track(&mut self, id: Id) -> Option<Track> {
        let index = self.tracks.iter().position(|t| t.id == id)?;
        let track = self.tracks.remove(index);
        self.mix();
        Some(track)
    }

    /// False if there is no such track.
    pub fn set_strip(&mut self, id: Id, strip: Strip) -> bool {
        let Some(track) = self.tracks.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        track.strip = strip;
        self.mix();
        true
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
        std::mem::replace(&mut self.map, map)
    }

    /// The part to repeat, in ticks.
    pub fn set_cycle(&mut self, cycle: Option<(u32, u32)>) {
        self.cycle = cycle.filter(|(start, end)| start < end);
    }

    pub fn play(&mut self) {
        if !self.playing {
            self.playing = true;
            self.settle();
        }
    }

    /// The playhead stays where it is.
    pub fn stop(&mut self) {
        self.playing = false;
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
        for (left, right) in left.chunks_mut(FRAMES).zip(right.chunks_mut(FRAMES)) {
            let frames = left.len().min(right.len());
            let mut clock = clock!(self);
            left.fill(0.0);
            right.fill(0.0);
            for track in &mut self.tracks {
                track.render(clock, frames);
                for (out, side) in [(&mut *left, &track.left), (&mut *right, &track.right)] {
                    out.iter_mut().zip(side).for_each(|(o, s)| *o += s);
                }
            }
            let mut done = 0;
            while done < frames {
                done += clock.advance(frames - done).0;
            }
            self.at = clock.at;
        }
    }
}
