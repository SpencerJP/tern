//! The synth engine. Knows nothing about plugins, windows, networks or audio devices.
//!
//! The plugin, the CLI and (later) the dev host all call `Engine::process`, so what the CLI
//! renders is what Live plays.

mod fx_unit;
pub mod modulation;
mod module;
pub mod modules;
pub mod params;
pub mod patch;
mod rack;
pub mod registry;
mod setup;
mod user_sample;
mod user_table;
mod voice;

pub use fx_unit::FxUnit;
pub use modulation::{LfoShape, ModTable, Point, Route};
pub use module::{
    BlockCtx, CHUNK, Effect, FxCtx, ModSource, Oscillator, ParamBlock, Playhead, SourceCtx,
    VoiceFilter,
};
pub use params::{Layout, Param, ParamDesc, Range, Unit, layout};
pub use patch::{Patch, parse_json};
pub use rack::{FxOrder, MAX_EFFECTS};
pub use setup::Setup;
pub use user_sample::{MAX_SAMPLES, Sample, UserSample};
pub use user_table::{FrameEdit, UserTable, harmonics};

use tern_dsp::{FlushToZero, LinearSmoother, Random, Wavetable, db_to_gain};
pub use tern_dsp::{TableData, Wavetable as Table};
use voice::{Chunk, Voice};

pub const MAX_VOICES: usize = 32;
/// Notes that can sound at once when it is lean.
pub const LEAN_VOICES: usize = 8;
/// The most voices whose playheads are shown.
pub const SHOWN_VOICES: usize = 8;
/// Headroom, so a chord does not clip.
const VOICE_GAIN: f32 = 0.25;
/// Makes up 6 dB after the effects, to sit nearer other synths. Effects still get the level above.
const OUTPUT_GAIN: f32 = 2.0;
/// A safety net on the way out, 24 dB over full scale. Normal patches never get near it.
const CEILING: f32 = 16.0;

/// Holds `sample` within the ceiling. NaN becomes silence.
fn safe(sample: f32) -> f32 {
    if sample.is_nan() {
        0.0
    } else {
        sample.clamp(-CEILING, CEILING)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    NoteOn {
        note: u8,
        velocity: f32,
    },
    NoteOff {
        note: u8,
    },
    AllNotesOff,
    /// The modulation wheel, 0 to 1.
    ModWheel {
        value: f32,
    },
    /// Channel aftertouch, 0 to 1.
    Aftertouch {
        value: f32,
    },
    /// The pitch wheel, -1 to 1, with 0 in the middle.
    PitchBend {
        value: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimedEvent {
    /// Sample offset from the start of the block.
    pub offset: usize,
    pub event: Event,
}

/// What the host says of its song.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Transport {
    pub tempo: f32,
    pub playing: bool,
    /// Where the song is at the start of the block. With it, a free LFO sounds the same wherever
    /// playback began.
    pub position: Option<Position>,
}

/// A place in a song, from its start. Both are given, as the tempo may have changed on the way.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Position {
    /// Quarter notes.
    pub beats: f64,
    pub seconds: f64,
}

impl Position {
    fn is_finite(&self) -> bool {
        self.beats.is_finite() && self.seconds.is_finite()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EngineConfig {
    /// For random phase. The same seed and notes give the same audio.
    pub seed: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum VoiceMode {
    Poly,
    Mono,
    Legato,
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
    /// The user's recording, for whichever source plays one.
    sample: Option<Box<Sample>>,
    /// Samples processed since the last reset. Chunk boundaries follow this, not the host's
    /// buffers, so the buffer size does not change the sound.
    clock: u64,
    notes_started: u64,
    mods: Box<ModTable>,
    /// Drawn LFO shapes, by modulation source.
    shapes: Vec<Option<Box<LfoShape>>>,
    modwheel: f32,
    /// Where the pitch wheel is, -1 to 1.
    bend: f32,
    aftertouch: f32,
    tempo: f32,
    position: Option<Position>,
    /// Keys that are down, newest last, for mono and legato. Never grows past its capacity.
    held: Vec<(u8, f32)>,
    /// The last note played, to glide from.
    last_note: Option<u8>,
    /// The master gain the last chunk ended on, in dB.
    gain: Option<f32>,
    rack: rack::Rack,
    /// Chunks in a row in which it was asleep and nothing moved. After two, another would leave
    /// everything as it is.
    still: u8,
    lean: bool,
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
        let sources = modulation::sources().len();
        Self {
            config,
            sample_rate: 48_000.0,
            voices: (0..MAX_VOICES).map(|_| Voice::new(layout())).collect(),
            smoothers: defaults.iter().map(|v| LinearSmoother::new(*v)).collect(),
            start: defaults.clone(),
            end: defaults,
            random: Random::new(config.seed),
            imported: Default::default(),
            sample: None,
            clock: 0,
            notes_started: 0,
            mods: Box::default(),
            shapes: (0..sources).map(|_| None).collect(),
            modwheel: 0.0,
            bend: 0.0,
            aftertouch: 0.0,
            tempo: 120.0,
            position: None,
            held: Vec::with_capacity(128),
            last_note: None,
            gain: None,
            rack: rack::Rack::new(),
            still: 0,
            lean: false,
        }
    }

    /// Has it do with fewer voices and copies of them, for a machine that cannot keep up. It
    /// sounds thinner. Real-time safe.
    pub fn set_lean(&mut self, lean: bool) {
        self.lean = lean;
    }

    /// Replaces the modulation matrix. Real-time safe, but the returned one must be dropped off
    /// the audio thread.
    pub fn swap_mods(&mut self, mods: Box<ModTable>) -> Box<ModTable> {
        for voice in &mut self.voices {
            voice.refresh();
        }
        self.rack.forget_modulation();
        self.still = 0;
        std::mem::replace(&mut self.mods, mods)
    }

    /// Gives a modulation source (by its place in `modulation::sources()`) a drawn shape, or
    /// takes it away. As `swap_mods`.
    pub fn swap_shape(
        &mut self,
        source: usize,
        shape: Option<Box<LfoShape>>,
    ) -> Option<Box<LfoShape>> {
        match self.shapes.get_mut(source) {
            Some(slot) => std::mem::replace(slot, shape),
            None => shape,
        }
    }

    /// Where modulation has each parameter it moves, by the newest voice still sounding. For
    /// showing on screen. Real-time safe.
    pub fn modulated(&self, mut found: impl FnMut(usize, f32)) {
        let sounding = self.voices.iter().filter(|v| v.is_active());
        let Some(voice) = sounding.max_by_key(|v| v.age()) else {
            return;
        };
        for param in self.mods.destinations() {
            found(param, voice.param(param));
        }
    }

    /// Where the modulation sources of the newest voices still sounding have got to, newest
    /// first: the voice's number, the source's place in `modulation::sources()`, and where it is.
    /// For showing on screen. Real-time safe.
    pub fn playheads(&self, mut found: impl FnMut(usize, usize, Playhead)) {
        // The newest so far, newest first, with no allocation.
        let mut newest: [Option<(u64, usize)>; SHOWN_VOICES] = [None; SHOWN_VOICES];
        for (number, voice) in self.voices.iter().enumerate() {
            if !voice.is_active() {
                continue;
            }
            let mut moving = Some((voice.age(), number));
            for slot in &mut newest {
                if moving.map(|m| m.0) > slot.map(|s| s.0) {
                    std::mem::swap(slot, &mut moving);
                }
            }
        }
        for (_, number) in newest.into_iter().flatten() {
            if let Some(voice) = self.voices.get(number) {
                voice.playheads(self.mods.used, |source, at| found(number, source, at));
            }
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
        self.rack.prepare(sample_rate);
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

    /// Loads a recording for the noise, or takes it away. As `swap_table`.
    pub fn swap_sample(&mut self, sample: Option<Box<Sample>>) -> Option<Box<Sample>> {
        std::mem::replace(&mut self.sample, sample)
    }

    /// Changes the order of the effects. Real-time safe.
    pub fn set_fx_order(&mut self, order: FxOrder) {
        self.rack.set_order(order);
        self.still = 0;
    }

    /// How long the effects that are on may ring after the notes end. Allocates: for offline use.
    pub fn tail_seconds(&self) -> f32 {
        let values: Vec<f32> = self.smoothers.iter().map(LinearSmoother::target).collect();
        self.rack.tail_seconds(&values)
    }

    /// Whether it is silent and will stay so until a note starts.
    pub fn asleep(&self) -> bool {
        !self.voices.iter().any(Voice::is_active) && self.rack.asleep()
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
        self.held.clear();
        self.last_note = None;
        self.gain = None;
        self.rack.reset();
        self.still = 0;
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
        if value != smoother.target() {
            self.still = 0;
        }
        if param.desc.smoothing_ms > 0.0 {
            smoother.set_target(value);
        } else {
            smoother.snap(value);
        }
    }

    /// As `set_param`, but gets there in exactly this many samples, or at once for 0. For a host
    /// that says where a parameter is to be at the end of each step. Whole numbers, choices and
    /// switches change as they always do. Real-time safe.
    pub fn glide_param(&mut self, index: usize, value: f32, samples: u32) {
        let Some(param) = layout().params.get(index) else {
            return;
        };
        if !value.is_finite() {
            return;
        }
        if param.desc.range.is_stepped() && samples > 0 {
            return self.set_param(index, value);
        }
        if let Some(smoother) = self.smoothers.get_mut(index) {
            self.still = 0;
            smoother.glide(param.desc.range.clamp(value), samples);
        }
    }

    /// Acts on a note or controller right now, at the current position.
    pub fn handle(&mut self, event: Event) {
        let unit = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        match event {
            Event::NoteOn { note, velocity } => self.note_on(note, unit(velocity)),
            Event::NoteOff { note } => self.note_off(note),
            Event::AllNotesOff => {
                self.held.clear();
                self.voices.iter_mut().for_each(Voice::release);
            }
            Event::ModWheel { value } => self.modwheel = unit(value),
            Event::Aftertouch { value } => self.aftertouch = unit(value),
            Event::PitchBend { value } => {
                self.bend = if value.is_finite() {
                    value.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
            }
        }
    }

    fn voice_mode(&self) -> VoiceMode {
        match self.smoothers[modules::master::MODE].target() as usize {
            1 => VoiceMode::Mono,
            2 => VoiceMode::Legato,
            _ => VoiceMode::Poly,
        }
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        self.still = 0;
        self.held.retain(|(n, _)| *n != note);
        if self.held.len() < self.held.capacity() {
            self.held.push((note, velocity));
        }
        let mode = self.voice_mode();
        let index = if mode == VoiceMode::Poly {
            self.pick_voice()
        } else {
            // One voice. Any left over from playing chords are let go.
            self.voices.iter_mut().skip(1).for_each(Voice::release);
            0
        };
        let last = self.last_note.replace(note).map(f32::from);
        self.notes_started += 1;
        let voice = &mut self.voices[index];
        if mode != VoiceMode::Poly && voice.is_held() {
            voice.retarget(note, velocity, mode == VoiceMode::Mono);
            return;
        }
        // Legato only glides between keys that overlap.
        let glide_from = last.filter(|_| mode != VoiceMode::Legato);
        voice.start(
            note,
            velocity,
            glide_from,
            self.notes_started,
            &self.smoothers,
            &mut self.random,
        );
    }

    fn note_off(&mut self, note: u8) {
        let held = self.held.len();
        self.held.retain(|(n, _)| *n != note);
        let was_down = self.held.len() < held;
        let mode = self.voice_mode();
        let others = usize::from(mode != VoiceMode::Poly);
        for voice in self.voices.iter_mut().skip(others) {
            if voice.note() == note {
                voice.release();
            }
        }
        if mode == VoiceMode::Poly {
            return;
        }
        let voice = &mut self.voices[0];
        if !(was_down && voice.is_held() && voice.note() == note) {
            return;
        }
        // Back to the newest key that is still down.
        match self.held.last() {
            Some(&(note, velocity)) => {
                voice.retarget(note, velocity, mode == VoiceMode::Mono);
                self.last_note = Some(note);
            }
            None => voice.release(),
        }
    }

    /// A free voice, else the oldest released one, else the oldest.
    fn pick_voice(&self) -> usize {
        let full = self.lean && self.voices.iter().filter(|v| v.is_active()).count() >= LEAN_VOICES;
        let free = self.voices.iter().position(|v| !v.is_active());
        free.filter(|_| !full).unwrap_or_else(|| {
            let ranked = self.voices.iter().enumerate();
            ranked
                .filter(|(_, v)| v.is_active())
                .min_by_key(|(_, v)| (v.is_held(), v.age()))
                .map_or(0, |(i, _)| i)
        })
    }

    /// Real-time safe. `events` must be sorted by offset. The block is split at each event and
    /// every `CHUNK` samples, and nothing is buffered, so the engine adds no latency.
    pub fn process(&mut self, out: [&mut [f32]; 2], events: &[TimedEvent], transport: &Transport) {
        let _flush = FlushToZero::enable();
        self.tempo = transport.tempo;
        let [left, right] = out;
        let len = left.len().min(right.len());
        if events.is_empty() && self.still >= 2 {
            left[..len].fill(0.0);
            right[..len].fill(0.0);
            self.clock += len as u64;
            return;
        }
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
            let known = transport.position.filter(Position::is_finite);
            self.position = known.map(|start| {
                let tempo = if self.tempo > 0.0 { self.tempo } else { 120.0 };
                let seconds = pos as f64 / f64::from(self.sample_rate);
                Position {
                    beats: start.beats + seconds * f64::from(tempo) / 60.0,
                    seconds: start.seconds + seconds,
                }
            });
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
        let mut moving = false;
        for (i, smoother) in self.smoothers.iter_mut().enumerate() {
            self.start[i] = smoother.current();
            self.end[i] = smoother.advance(len as u32);
            moving |= self.start[i] != smoother.target();
        }
        left.fill(0.0);
        right.fill(0.0);
        let chunk = Chunk {
            start: &self.start,
            end: &self.end,
            sample_rate: self.sample_rate,
            imported: &self.imported,
            sample: self.sample.as_deref(),
            mods: &self.mods,
            shapes: &self.shapes,
            tempo: self.tempo,
            clock: self.clock,
            position: self.position,
            modwheel: self.modwheel,
            bend: self.bend,
            aftertouch: self.aftertouch,
            lean: self.lean,
        };
        // Settings of the whole synth follow the newest voice's modulation.
        let gain_param = modules::master::GAIN;
        let mut dry: voice::Bus = [[0.0; CHUNK]; 2];
        let mut newest = (0, self.end[gain_param]);
        for voice in self.voices.iter_mut().filter(|v| v.is_active()) {
            voice.render(left, right, &mut dry, &chunk);
            if voice.age() >= newest.0 {
                newest = (voice.age(), voice.param(gain_param));
                self.rack.follow(|i| voice.param(i) - self.end[i]);
            }
        }
        for sample in left.iter_mut().chain(right.iter_mut()) {
            *sample *= VOICE_GAIN;
        }
        self.rack.process(left, right, &self.end, self.tempo);
        for (out, past) in [&mut *left, &mut *right].into_iter().zip(&dry) {
            for (sample, past) in out.iter_mut().zip(past) {
                *sample += past * VOICE_GAIN;
            }
        }
        // The master module is first in the registry, so its parameters start at 0.
        let db = newest.1;
        let from = db_to_gain(self.gain.unwrap_or(db));
        self.gain = Some(db);
        let step = (db_to_gain(db) - from) / len as f32;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let gain = (from + step * (i + 1) as f32) * OUTPUT_GAIN;
            *l = safe(*l * gain);
            *r = safe(*r * gain);
        }
        self.clock += len as u64;
        self.still = match !moving && self.rack.resting() && self.asleep() {
            true => self.still.saturating_add(1),
            false => 0,
        };
    }
}

#[cfg(test)]
mod tests;
