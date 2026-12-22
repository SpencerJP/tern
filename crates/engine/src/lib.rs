//! The synth engine. Knows nothing about plugins, windows, networks or audio devices.
//!
//! The plugin, the CLI and (later) the dev host all call `Engine::process`, so what the CLI
//! renders is what Live plays.

mod module;
pub mod modules;
pub mod params;
pub mod patch;
pub mod registry;
mod user_table;
mod voice;

pub use module::{BlockCtx, CHUNK, ModSource, Oscillator, ParamBlock};
pub use params::{Layout, Param, ParamDesc, Range, Unit, layout};
pub use patch::Patch;
pub use user_table::UserTable;

pub use tern_dsp::Wavetable as Table;
use tern_dsp::{FlushToZero, LinearSmoother, Random, Wavetable, db_to_gain};
use voice::Voice;

pub const MAX_VOICES: usize = 32;
/// Headroom, so a chord does not clip.
const VOICE_GAIN: f32 = 0.25;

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

/// The host's song position. Tempo-synced LFOs will use it in M4.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Transport {
    pub tempo: f32,
    pub playing: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EngineConfig {
    /// For random phase. The same seed and notes give the same audio.
    pub seed: u64,
}

pub struct Engine {
    config: EngineConfig,
    sample_rate: f32,
    voices: Vec<Voice>,
    smoothers: Vec<LinearSmoother>,
    /// Parameter values at the start and end of the current chunk.
    start: Vec<f32>,
    end: Vec<f32>,
    random: Random,
    /// The user's wavetable for each oscillator.
    imported: [Option<Box<Wavetable>>; modules::osc::SLOTS],
    /// Samples processed since the last reset. Chunk boundaries follow this, not the host's
    /// buffers, so the buffer size does not change the sound.
    clock: u64,
    notes_started: u64,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new(EngineConfig::default())
    }
}

impl Engine {
    /// Allocates everything the engine will ever use.
    pub fn new(config: EngineConfig) -> Self {
        let defaults = layout().defaults();
        // Built now, because the first use allocates.
        modules::tables::tables();
        modules::noise::samples();
        Self {
            config,
            sample_rate: 48_000.0,
            voices: (0..MAX_VOICES).map(|_| Voice::new(layout())).collect(),
            smoothers: defaults.iter().map(|v| LinearSmoother::new(*v)).collect(),
            start: defaults.clone(),
            end: defaults,
            random: Random::new(config.seed),
            imported: Default::default(),
            clock: 0,
            notes_started: 0,
        }
    }

    /// Not real-time. Call before processing starts.
    pub fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for (smoother, param) in self.smoothers.iter_mut().zip(&layout().params) {
            smoother.prepare(sample_rate, param.desc.smoothing_ms);
        }
        for voice in &mut self.voices {
            voice.prepare(sample_rate);
        }
        self.reset();
    }

    /// Gives oscillator `osc` (from 0) a wavetable, or takes it away. Real-time safe, but the
    /// returned one must be dropped off the audio thread.
    pub fn swap_table(
        &mut self,
        osc: usize,
        table: Option<Box<Wavetable>>,
    ) -> Option<Box<Wavetable>> {
        match self.imported.get_mut(osc) {
            Some(slot) => std::mem::replace(slot, table),
            None => table,
        }
    }

    /// Silences everything and applies pending parameter changes at once.
    pub fn reset(&mut self) {
        for (i, smoother) in self.smoothers.iter_mut().enumerate() {
            smoother.snap(smoother.target());
            self.start[i] = smoother.target();
            self.end[i] = smoother.target();
        }
        for voice in &mut self.voices {
            voice.reset();
        }
        self.random = Random::new(self.config.seed);
        self.clock = 0;
        self.notes_started = 0;
    }

    /// Changes a parameter, by its position in `layout()`, in real units. Real-time safe.
    pub fn set_param(&mut self, index: usize, value: f32) {
        let Some(param) = layout().params.get(index) else {
            return;
        };
        if !value.is_finite() {
            return;
        }
        let value = param.desc.range.clamp(value);
        let smoother = &mut self.smoothers[index];
        if param.desc.smoothing_ms > 0.0 {
            smoother.set_target(value);
        } else {
            smoother.snap(value);
        }
    }

    /// Acts on a note right now, at the current position.
    pub fn handle(&mut self, event: Event) {
        match event {
            Event::NoteOn { note, velocity } => {
                self.notes_started += 1;
                let index = self.pick_voice();
                self.voices[index].start(
                    note,
                    velocity.clamp(0.0, 1.0),
                    self.notes_started,
                    &self.smoothers,
                    &mut self.random,
                );
            }
            Event::NoteOff { note } => {
                for voice in self.voices.iter_mut().filter(|v| v.note() == note) {
                    voice.release();
                }
            }
            Event::AllNotesOff => self.voices.iter_mut().for_each(Voice::release),
        }
    }

    /// A free voice, else the oldest released one, else the oldest.
    fn pick_voice(&self) -> usize {
        let free = self.voices.iter().position(|v| !v.is_active());
        free.unwrap_or_else(|| {
            let ranked = self.voices.iter().enumerate();
            ranked
                .min_by_key(|(_, v)| (v.is_held(), v.age()))
                .map_or(0, |(i, _)| i)
        })
    }

    /// Real-time safe. `events` must be sorted by offset. The block is split at each event and
    /// every `CHUNK` samples, and nothing is buffered, so the engine adds no latency.
    pub fn process(&mut self, out: [&mut [f32]; 2], events: &[TimedEvent], _transport: &Transport) {
        let _flush = FlushToZero::enable();
        let [left, right] = out;
        let len = left.len().min(right.len());
        let mut events = events.iter().peekable();
        let mut pos = 0;
        while pos < len {
            while let Some(timed) = events.next_if(|e| e.offset <= pos) {
                self.handle(timed.event);
            }
            let to_boundary = CHUNK - (self.clock % CHUNK as u64) as usize;
            let mut end = len.min(pos + to_boundary);
            if let Some(next) = events.peek() {
                end = end.min(next.offset);
            }
            self.render(&mut left[pos..end], &mut right[pos..end]);
            pos = end;
        }
        // Events at or past the end of the block still count.
        for timed in events {
            self.handle(timed.event);
        }
    }

    /// At most `CHUNK` samples.
    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len();
        for (i, smoother) in self.smoothers.iter_mut().enumerate() {
            self.start[i] = smoother.current();
            self.end[i] = smoother.advance(len as u32);
        }
        left.fill(0.0);
        right.fill(0.0);
        for voice in self.voices.iter_mut().filter(|v| v.is_active()) {
            voice.render(
                left,
                right,
                &self.start,
                &self.end,
                self.sample_rate,
                &self.imported,
            );
        }
        // The master module is first in the registry, so its parameters start at 0.
        let gain = modules::master::GAIN;
        let from = db_to_gain(self.start[gain]) * VOICE_GAIN;
        let step = (db_to_gain(self.end[gain]) * VOICE_GAIN - from) / len as f32;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let gain = from + step * (i + 1) as f32;
            *l *= gain;
            *r *= gain;
        }
        self.clock += len as u64;
    }
}

#[cfg(test)]
mod tests;
