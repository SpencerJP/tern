//! What a module implements. Calls happen once per chunk per voice, never per sample.

use tern_dsp::{Random, Wavetable};

use crate::{
    Position, Sample,
    modulation::LfoShape,
    params::{ParamDesc, Range, Unit},
};

/// The longest stretch of samples processed in one go. Chunks also end at every note event.
pub const CHUNK: usize = 32;

/// Every oscillator starts its parameters with these five, which the engine handles itself:
/// [`on`], [`level`], [`pan`], [`phase`], [`random_phase`].
pub const ON: usize = 0;
pub const LEVEL: usize = 1;
pub const PAN: usize = 2;
pub const PHASE: usize = 3;
pub const RANDOM: usize = 4;

/// One module slot's parameter values for the current chunk, in the order of its descriptions.
#[derive(Debug, Clone, Copy)]
pub struct ParamBlock<'a> {
    pub(crate) start: &'a [f32],
    pub(crate) end: &'a [f32],
}

impl ParamBlock<'_> {
    /// The value at the end of the chunk.
    pub fn get(&self, index: usize) -> f32 {
        self.end[index]
    }

    /// Values at the start and end of the chunk, for interpolating without zipper noise.
    pub fn ramp(&self, index: usize) -> (f32, f32) {
        (self.start[index], self.end[index])
    }
}

#[derive(Clone, Copy)]
pub struct BlockCtx<'a> {
    pub sample_rate: f32,
    /// The voice's MIDI note.
    pub note: f32,
    /// The next oscillator's output, for FM, AM and RM. As long as the chunk.
    pub modulator: &'a [f32],
    /// The wavetable loaded into this slot by the user, if any.
    pub imported: Option<&'a Wavetable>,
    /// The recording loaded by the user, if any.
    pub sample: Option<&'a Sample>,
    /// Do less where that is thinner but still the same sound (`Engine::set_lean`).
    pub lean: bool,
}

/// Per-voice sound source. It writes stereo at full level; the engine applies level and pan.
pub trait Oscillator: Send {
    /// Starts a note. `phase` and `spread` are in cycles; each copy starts at `phase` plus a
    /// random part of `spread`.
    fn reset(&mut self, phase: f32, spread: f32, random: &mut Random);
    /// Overwrites both buffers, which are as long as each other and at most `CHUNK`.
    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, cx: &BlockCtx);
    /// Whose output it wants as `BlockCtx::modulator`, if anyone's.
    fn modulator(&self, _params: ParamBlock) -> Option<Modulator> {
        None
    }
}

/// A sound source that can modulate another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modulator {
    /// The slot of the same module after this one.
    Next,
    /// The slot of the same module before this one.
    Previous,
    /// The first slot of the module with this ID.
    Module(&'static str),
}

/// Where a sound source goes. Only add at the end.
pub const ROUTES: &[&str] = &["Filter 1", "Filter 2", "Both", "Direct", "No Effects"];

/// Every sound source ends its first set of parameters with this one.
pub const fn route_param() -> ParamDesc {
    stepped("route", "Route", Range::Choice(ROUTES), 0.0)
}

/// Every oscillator's pitch offset. Unlike the stepped pitch controls it can be modulated,
/// which is what makes drops and sweeps.
pub const fn pitch_param() -> ParamDesc {
    let range = Range::Linear {
        min: -48.0,
        max: 48.0,
    };
    number("pitch", "Pitch", range, 0.0, Unit::Semitones)
}

/// Per-voice filter. Works in place on at most `CHUNK` samples.
pub trait VoiceFilter: Send {
    fn prepare(&mut self, sample_rate: f32);
    fn reset(&mut self);
    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock);
}

/// Every effect starts its parameters with these two, which the rack handles itself.
pub const FX_ON: usize = 0;
pub const FX_MIX: usize = 1;

pub const fn fx_on() -> ParamDesc {
    // Ramped, so bypassing does not click.
    ParamDesc {
        smoothing_ms: 5.0,
        ..stepped("on", "On", Range::Bool, 0.0)
    }
}

pub const fn fx_mix(default: f32) -> ParamDesc {
    percent("mix", "Mix", default)
}

#[derive(Clone, Copy)]
pub struct FxCtx {
    pub sample_rate: f32,
    pub tempo: f32,
}

/// One effect on the whole synth. It turns what it is given into the fully wet sound, at most
/// `CHUNK` samples at a time.
pub trait Effect: Send {
    /// May allocate.
    fn prepare(&mut self, sample_rate: f32);
    fn reset(&mut self);
    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, cx: &FxCtx);
    /// How long it may keep sounding after its input stops.
    fn tail_seconds(&self, _params: ParamBlock) -> f32 {
        0.0
    }
}

/// What a modulation source may need to know.
#[derive(Clone, Copy)]
pub struct SourceCtx<'a> {
    pub tempo: f32,
    /// Samples since playback began, at the start of the chunk.
    pub clock: u64,
    /// Where the song is then, if the host says.
    pub position: Option<Position>,
    /// The shape drawn for this slot, if any.
    pub shape: Option<&'a LfoShape>,
}

/// Where a modulation source has got to, for showing on screen.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Playhead {
    /// Which part of its shape it is in, numbered as the module likes.
    pub stage: u8,
    /// How far through that part, 0 to 1.
    pub progress: f32,
    /// What it is putting out.
    pub level: f32,
}

/// Per-voice control signal in 0..1.
pub trait ModSource: Send {
    fn prepare(&mut self, sample_rate: f32);
    fn reset(&mut self);
    /// Restarts from the current level, so retriggering does not click.
    fn note_on(&mut self);
    fn note_off(&mut self);
    fn process(&mut self, out: &mut [f32], params: ParamBlock, cx: &SourceCtx);
    fn is_finished(&self) -> bool;
    /// Where it is, or `None` if it has nowhere to show. Real-time safe.
    fn playhead(&self) -> Option<Playhead> {
        None
    }
}

/// A knob that changes smoothly.
pub const fn number(
    id: &'static str,
    name: &'static str,
    range: Range,
    default: f32,
    unit: Unit,
) -> ParamDesc {
    ParamDesc {
        id,
        name,
        range,
        default,
        unit,
        smoothing_ms: 5.0,
        modulatable: true,
    }
}

/// A switch, choice or whole number.
pub const fn stepped(
    id: &'static str,
    name: &'static str,
    range: Range,
    default: f32,
) -> ParamDesc {
    ParamDesc {
        id,
        name,
        range,
        default,
        unit: Unit::None,
        smoothing_ms: 0.0,
        modulatable: false,
    }
}

pub const fn percent(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    let range = Range::Linear {
        min: 0.0,
        max: 100.0,
    };
    number(id, name, range, default, Unit::Percent)
}

pub const fn both_ways(id: &'static str, name: &'static str, unit: Unit) -> ParamDesc {
    let range = Range::Linear {
        min: -100.0,
        max: 100.0,
    };
    number(id, name, range, 0.0, unit)
}

/// The five parameters every oscillator starts with. `random` is how random the start phase is.
pub const fn shared_params(random: f32) -> [ParamDesc; 5] {
    [
        // Ramped, so switching an oscillator does not click.
        ParamDesc {
            smoothing_ms: 5.0,
            ..stepped("on", "On", Range::Bool, 0.0)
        },
        percent("level", "Level", 75.0),
        both_ways("pan", "Pan", Unit::Percent),
        ParamDesc {
            modulatable: false,
            ..percent("phase", "Phase", 25.0)
        },
        ParamDesc {
            modulatable: false,
            ..percent("random", "Random Phase", random)
        },
    ]
}
