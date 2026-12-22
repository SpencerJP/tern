//! The synth engine. Knows nothing about plugins, windows, networks or audio devices.
//!
//! M0 version: a polyphonic sine and one gain parameter. M1 replaces the parameter table with
//! the module registry; `process` keeps this shape.

mod params;
pub use params::{PARAMS, ParamDesc, STRESS_PARAM_COUNT, param_index, stress_param_id};

use tern_dsp::{LinearSmoother, db_to_gain, note_to_hz};

const MAX_VOICES: usize = 16;
const ATTACK_SECONDS: f32 = 0.002;
const RELEASE_SECONDS: f32 = 0.02;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    NoteOn { note: u8, velocity: f32 },
    NoteOff { note: u8 },
    AllNotesOff,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimedEvent {
    /// Sample offset from the start of the block.
    pub offset: usize,
    pub event: Event,
}

#[derive(Debug, Clone, Copy, Default)]
struct Voice {
    active: bool,
    held: bool,
    note: u8,
    phase: f32,
    phase_inc: f32,
    level: f32,
    velocity: f32,
    age: u64,
}

pub struct Engine {
    sample_rate: f32,
    voices: [Voice; MAX_VOICES],
    gain: LinearSmoother,
    counter: u64,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            sample_rate: 48_000.0,
            voices: [Voice::default(); MAX_VOICES],
            gain: LinearSmoother::new(db_to_gain(PARAMS[0].default)),
            counter: 0,
        }
    }

    /// Not real-time safe in later milestones. Call before processing starts.
    pub fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.gain.prepare(sample_rate, 10.0);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.voices = [Voice::default(); MAX_VOICES];
    }

    pub fn set_gain_db(&mut self, db: f32) {
        self.gain.set_target(db_to_gain(db));
    }

    /// Real-time safe. `events` must be sorted by offset. The block is split at each event, and
    /// nothing is buffered, so the engine adds no latency.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], events: &[TimedEvent]) {
        let len = left.len().min(right.len());
        let mut pos = 0;
        for timed in events {
            let end = timed.offset.min(len);
            if end > pos {
                self.render(&mut left[pos..end], &mut right[pos..end]);
                pos = end;
            }
            self.handle(timed.event);
        }
        if pos < len {
            self.render(&mut left[pos..len], &mut right[pos..len]);
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::NoteOn { note, velocity } => {
                self.counter += 1;
                let index = self.pick_voice();
                let voice = &mut self.voices[index];
                // Keep phase and level when stealing, so the change does not click.
                if !voice.active {
                    voice.phase = 0.0;
                    voice.level = 0.0;
                }
                voice.active = true;
                voice.held = true;
                voice.note = note;
                voice.velocity = velocity;
                voice.age = self.counter;
                voice.phase_inc = note_to_hz(note as f32) / self.sample_rate;
            }
            Event::NoteOff { note } => {
                for voice in self.voices.iter_mut().filter(|v| v.note == note) {
                    voice.held = false;
                }
            }
            Event::AllNotesOff => self.voices.iter_mut().for_each(|v| v.held = false),
        }
    }

    /// A free voice, else the oldest released one, else the oldest.
    fn pick_voice(&self) -> usize {
        let mut best = 0;
        for (i, voice) in self.voices.iter().enumerate() {
            if !voice.active {
                return i;
            }
            let current = &self.voices[best];
            if (voice.held, voice.age) < (current.held, current.age) {
                best = i;
            }
        }
        best
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let attack = 1.0 / (ATTACK_SECONDS * self.sample_rate);
        let release = 1.0 / (RELEASE_SECONDS * self.sample_rate);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let mut sum = 0.0;
            for voice in self.voices.iter_mut().filter(|v| v.active) {
                if voice.held {
                    voice.level = (voice.level + attack).min(1.0);
                } else {
                    voice.level -= release;
                    if voice.level <= 0.0 {
                        voice.active = false;
                        continue;
                    }
                }
                voice.phase += voice.phase_inc;
                voice.phase -= voice.phase.floor();
                sum += (voice.phase * std::f32::consts::TAU).sin() * voice.level * voice.velocity;
            }
            let out = sum * 0.25 * self.gain.next_value();
            *l = out;
            *r = out;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note_on(offset: usize) -> TimedEvent {
        let event = Event::NoteOn {
            note: 69,
            velocity: 1.0,
        };
        TimedEvent { offset, event }
    }

    fn note_off(offset: usize) -> TimedEvent {
        let event = Event::NoteOff { note: 69 };
        TimedEvent { offset, event }
    }

    fn render(total: usize, block: usize, events: &[TimedEvent], rate: f32) -> Vec<f32> {
        let mut engine = Engine::new();
        engine.prepare(rate);
        let (mut left, mut right) = (vec![0.0; total], vec![0.0; total]);
        let mut pos = 0;
        while pos < total {
            let end = (pos + block).min(total);
            let local: Vec<_> = events
                .iter()
                .filter(|e| (pos..end).contains(&e.offset))
                .map(|e| TimedEvent {
                    offset: e.offset - pos,
                    ..*e
                })
                .collect();
            engine.process(&mut left[pos..end], &mut right[pos..end], &local);
            pos = end;
        }
        left
    }

    #[test]
    fn zero_latency() {
        for start in [0, 1, 31, 32, 33, 500] {
            let out = render(1024, 64, &[note_on(start)], 48_000.0);
            assert!(
                out[..start].iter().all(|s| *s == 0.0),
                "sound before {start}"
            );
            assert!(out[start] != 0.0, "no sound on the note's sample, {start}");
        }
    }

    #[test]
    fn block_size_does_not_change_the_sound() {
        let events = [note_on(100), note_off(3000)];
        let reference = render(8192, 8192, &events, 48_000.0);
        for block in [1, 17, 64, 512, 2048] {
            let out = render(8192, block, &events, 48_000.0);
            assert_eq!(out, reference, "block {block}");
        }
    }

    #[test]
    fn pitch_is_right_at_every_sample_rate() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let out = render(rate as usize, 256, &[note_on(0)], rate);
            let crossings = out.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
            assert!((439..=441).contains(&crossings), "{crossings} Hz at {rate}");
        }
    }

    #[test]
    fn released_notes_end_in_silence() {
        let out = render(8000, 128, &[note_on(0), note_off(1000)], 48_000.0);
        assert!(out[4000..].iter().all(|s| *s == 0.0));
    }

    #[test]
    fn more_notes_than_voices_is_fine() {
        let events: Vec<_> = (0..64)
            .map(|i| TimedEvent {
                offset: i * 10,
                event: Event::NoteOn {
                    note: 30 + i as u8,
                    velocity: 1.0,
                },
            })
            .collect();
        let out = render(4096, 64, &events, 48_000.0);
        assert!(out.iter().all(|s| s.is_finite() && s.abs() < 8.0));
    }
}
