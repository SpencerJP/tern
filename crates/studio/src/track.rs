//! One track as the audio thread has it: an instrument, the notes it plays and how loud it is.
//!
//! A track works from its own copy of the playhead and shares nothing it can change, so tracks can
//! later be left out, frozen or spread over threads.

use tern_dsp::{LinearSmoother, db_to_gain};
use tern_engine::{Event, Position, Transport};
use tern_session::synth::Audio;
use tern_song::{Id, Played, TempoMap};

/// The most samples rendered in one go.
pub const FRAMES: usize = 1024;
/// How long a change of volume takes, so that it does not click.
const FADE_MS: f32 = 10.0;

/// Something that turns notes into sound, as a track's instrument does. A block is `begin`, then any number of `play` and
/// `render`, then `end`. All of it runs on the audio thread, so it must not allocate or wait.
pub trait Source: Send {
    fn begin(&mut self) {}
    /// Acts at the point rendered up to. Also called between blocks.
    fn play(&mut self, event: Event);
    fn render(&mut self, out: [&mut [f32]; 2], transport: &Transport);
    fn end(&mut self) {}
    /// Whether it is silent and will stay so until a note starts.
    fn asleep(&self) -> bool;
}

impl Source for Audio {
    fn begin(&mut self) {
        Audio::begin(self);
    }

    fn play(&mut self, event: Event) {
        Audio::play(self, event);
    }

    fn render(&mut self, out: [&mut [f32]; 2], transport: &Transport) {
        Audio::render(self, out, transport);
    }

    fn end(&mut self) {
        Audio::end(self);
    }

    fn asleep(&self) -> bool {
        Audio::asleep(self)
    }
}

/// Stands in for an instrument this version does not have.
pub struct Silence;

impl Source for Silence {
    fn play(&mut self, _: Event) {}

    fn render(&mut self, [left, right]: [&mut [f32]; 2], _: &Transport) {
        left.fill(0.0);
        right.fill(0.0);
    }

    fn asleep(&self) -> bool {
        true
    }
}

/// The playhead. Every note before `at` has been acted on, and none from `at` on.
#[derive(Clone, Copy)]
pub struct Clock<'a> {
    pub map: &'a TempoMap,
    pub rate: f64,
    pub playing: bool,
    /// Samples from the start of the song.
    pub at: u64,
    /// The first sample of the loop, and the first after it.
    pub cycle: Option<(u64, u64)>,
}

impl Clock<'_> {
    /// Moves on by at most `frames`, stopping where the loop ends. Returns how far, and whether
    /// it went back to the loop's start.
    pub fn advance(&mut self, frames: usize) -> (usize, bool) {
        if !self.playing {
            return (frames, false);
        }
        match self.cycle {
            // Started beyond the loop, it plays on to the end of the song.
            Some((start, end)) if start < end && self.at < end => {
                let left = usize::try_from(end - self.at).unwrap_or(usize::MAX);
                if left <= frames {
                    self.at = start;
                    return (left, true);
                }
            }
            _ => {}
        }
        self.at += frames as u64;
        (frames, false)
    }
}

/// How loud a track is, and where.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strip {
    pub gain_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
}

/// A note this track has started and not yet ended.
#[derive(Clone, Copy)]
struct Sounding {
    note: u32,
    /// Where it started and where it ends, in ticks. The start tells it from other notes.
    start: u32,
    end: u32,
}

pub struct Track {
    pub id: Id,
    pub strip: Strip,
    pub left: Box<[f32]>,
    pub right: Box<[f32]>,
    instrument: Box<dyn Source>,
    notes: Vec<Played>,
    /// The first note not yet started.
    next: usize,
    /// At most one for each pitch.
    sounding: [Sounding; 128],
    count: usize,
    gains: [LinearSmoother; 2],
    /// The loudest it has been on each side since someone last asked.
    peaks: [f32; 2],
}

/// The largest of these samples and what came before.
pub fn loudest(before: f32, side: &[f32]) -> f32 {
    side.iter().fold(before, |most, s| most.max(s.abs()))
}

/// The first note on or after a sample. `notes` are by time.
fn first_from(notes: &[Played], clock: &Clock) -> usize {
    notes.partition_point(|n| clock.map.sample(n.at, clock.rate) < clock.at)
}

impl Track {
    pub fn new(id: Id, instrument: Box<dyn Source>, strip: Strip, rate: f32) -> Self {
        let mut gains = [LinearSmoother::new(0.0), LinearSmoother::new(0.0)];
        gains.iter_mut().for_each(|g| g.prepare(rate, FADE_MS));
        Self {
            id,
            strip,
            left: vec![0.0; FRAMES].into(),
            right: vec![0.0; FRAMES].into(),
            instrument,
            notes: Vec::new(),
            next: 0,
            sounding: [Sounding {
                note: 0,
                start: 0,
                end: 0,
            }; 128],
            count: 0,
            gains,
            peaks: [0.0; 2],
        }
    }

    pub fn asleep(&self) -> bool {
        self.instrument.asleep()
    }

    /// How loud it has been on each side since the last call.
    pub fn take_peaks(&mut self) -> [f32; 2] {
        std::mem::take(&mut self.peaks)
    }

    /// How many notes it has started and not ended.
    pub fn sounding(&self) -> usize {
        self.count
    }

    /// `heard` is false if this or another track's switches silence it. Its notes go on unheard,
    /// so that it is in the right place when it comes back.
    pub fn mix(&mut self, heard: bool) {
        let strip = self.strip;
        let gain = if heard {
            db_to_gain(strip.gain_db)
        } else {
            0.0
        };
        // Turning one side down and never the other up, so a centred track is as it was made.
        let sides = [(1.0 - strip.pan).min(1.0), (1.0 + strip.pan).min(1.0)];
        for (smoother, side) in self.gains.iter_mut().zip(sides) {
            smoother.set_target(gain * side);
        }
    }

    /// Skips the fade to a new volume, for a track that has not been heard yet.
    pub fn mix_at_once(&mut self) {
        self.gains.iter_mut().for_each(|g| g.snap(g.target()));
    }

    /// Replaces the notes, which must be by time, and returns the old ones for freeing elsewhere.
    /// Of the notes that are sounding, those still in the list go on, to their new ends.
    pub fn swap_notes(&mut self, notes: Vec<Played>, clock: &Clock) -> Vec<Played> {
        let old = std::mem::replace(&mut self.notes, notes);
        self.next = first_from(&self.notes, clock);
        let mut i = 0;
        while i < self.count {
            let Sounding { note, start, .. } = self.sounding[i];
            let from = self.notes.partition_point(|n| n.at < start);
            let same = self.notes[from..]
                .iter()
                .take_while(|n| n.at == start)
                .find(|n| n.note == note);
            match same {
                // If its new end has passed, the next block ends it.
                Some(same) => {
                    self.sounding[i].end = same.end;
                    i += 1;
                }
                None => self.stop(i),
            }
        }
        old
    }

    /// Ends what it started and makes ready to play from the playhead.
    pub fn seek(&mut self, clock: &Clock) {
        self.silence();
        self.next = first_from(&self.notes, clock);
    }

    /// Ends every note it started. Keys that someone is holding are not among them.
    pub fn silence(&mut self) {
        while self.count > 0 {
            self.stop(self.count - 1);
        }
    }

    fn stop(&mut self, index: usize) {
        let note = self.sounding[index].note as u8;
        self.instrument.play(Event::NoteOff { note });
        self.count -= 1;
        self.sounding[index] = self.sounding[self.count];
    }

    /// Acts on everything due by the playhead: ends first, so a note can follow another of its
    /// pitch.
    fn act(&mut self, clock: &Clock) {
        let due = |tick| clock.map.sample(tick, clock.rate) <= clock.at;
        let mut i = 0;
        while i < self.count {
            if due(self.sounding[i].end) {
                self.stop(i);
            } else {
                i += 1;
            }
        }
        while let Some(&Played {
            at,
            end,
            velocity,
            note,
        }) = self.notes.get(self.next)
            && due(at)
        {
            self.next += 1;
            let ringing = &self.sounding[..self.count];
            if let Some(same) = ringing.iter().position(|s| s.note == note) {
                self.stop(same);
            }
            // Always so for a compiled list; checked because the list may come from outside.
            if note > 127 || self.count == self.sounding.len() {
                continue;
            }
            self.sounding[self.count] = Sounding {
                note,
                start: at,
                end,
            };
            self.count += 1;
            let note = note as u8;
            self.instrument.play(Event::NoteOn { note, velocity });
        }
    }

    /// The sample of the next thing to act on.
    fn next_event(&self, clock: &Clock) -> Option<u64> {
        let ends = self.sounding[..self.count].iter().map(|s| s.end);
        let tick = ends.chain(self.notes.get(self.next).map(|n| n.at)).min()?;
        Some(clock.map.sample(tick, clock.rate))
    }

    /// Fills the start of `left` and `right`, `frames` samples of them, at most `FRAMES`.
    pub fn render(&mut self, mut clock: Clock, frames: usize) {
        let frames = frames.min(FRAMES);
        self.instrument.begin();
        let mut done = 0;
        while done < frames {
            let mut most = frames - done;
            let moment = clock.map.moment(clock.at, clock.rate);
            let mut transport = Transport {
                tempo: moment.bpm as f32,
                playing: clock.playing,
                position: None,
            };
            if clock.playing {
                self.act(&clock);
                transport.position = Some(Position {
                    beats: moment.beats,
                    seconds: moment.seconds,
                });
                if let Some(event) = self.next_event(&clock) {
                    let until = event.saturating_sub(clock.at).max(1);
                    most = most.min(usize::try_from(until).unwrap_or(usize::MAX));
                }
            }
            let (moved, back) = clock.advance(most);
            let part = done..done + moved;
            let out = [&mut self.left[part.clone()], &mut self.right[part]];
            self.instrument.render(out, &transport);
            done += moved;
            if back {
                self.seek(&clock);
            }
        }
        self.instrument.end();

        let sides = [&mut self.left[..frames], &mut self.right[..frames]];
        let settings = self.gains.iter_mut().zip(&mut self.peaks);
        for (side, (gain, peak)) in sides.into_iter().zip(settings) {
            if gain.current() == gain.target() {
                let gain = gain.target();
                side.iter_mut().for_each(|s| *s *= gain);
            } else {
                side.iter_mut().for_each(|s| *s *= gain.advance(1));
            }
            *peak = loudest(*peak, side);
        }
    }
}
