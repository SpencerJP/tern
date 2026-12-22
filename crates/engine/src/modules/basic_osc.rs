//! Classic shapes. Saw and square are smoothed at their steps (PolyBLEP) to limit aliasing;
//! band-limited wavetables replace this as the main oscillator in M3.

use std::f32::consts::TAU;

use crate::{
    module::{BlockCtx, Oscillator, ParamBlock},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

/// How many oscillators the synth has.
pub const SLOTS: usize = 3;

// Positions in `PARAMS`. The engine handles the first five for every oscillator type.
pub const ON: usize = 0;
pub const LEVEL: usize = 1;
pub const PAN: usize = 2;
pub const PHASE: usize = 3;
pub const RANDOM: usize = 4;
const OCTAVE: usize = 5;
const SEMI: usize = 6;
const FINE: usize = 7;
const SHAPE: usize = 8;

pub const SHAPES: &[&str] = &["Sine", "Saw", "Square", "Triangle"];

const fn number(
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

const fn stepped(id: &'static str, name: &'static str, range: Range, default: f32) -> ParamDesc {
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

const fn percent(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    let range = Range::Linear {
        min: 0.0,
        max: 100.0,
    };
    number(id, name, range, default, Unit::Percent)
}

const fn both_ways(id: &'static str, name: &'static str, unit: Unit) -> ParamDesc {
    let range = Range::Linear {
        min: -100.0,
        max: 100.0,
    };
    number(id, name, range, 0.0, unit)
}

const PARAMS: &[ParamDesc] = &[
    // Ramped, so switching an oscillator does not click.
    ParamDesc {
        smoothing_ms: 5.0,
        ..stepped("on", "On", Range::Bool, 0.0)
    },
    percent("level", "Level", 75.0),
    both_ways("pan", "Pan", Unit::Percent),
    percent("phase", "Phase", 25.0),
    percent("random", "Random Phase", 0.0),
    stepped("octave", "Octave", Range::Steps { min: -4, max: 4 }, 0.0),
    stepped("semi", "Semitones", Range::Steps { min: -12, max: 12 }, 0.0),
    both_ways("fine", "Fine", Unit::Cents),
    stepped("basic.shape", "Shape", Range::Choice(SHAPES), 1.0),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Osc,
    id: "osc",
    name: "Osc",
    slots: SLOTS,
    numbered: true,
    params: PARAMS,
    first_slot_defaults: &[("on", 1.0)],
    factory: Factory::Osc(|| Box::<BasicOsc>::default()),
};

#[derive(Default)]
struct BasicOsc {
    /// In cycles, 0..1.
    phase: f32,
}

/// The correction around a step of height 2 at phase 0. `step` is the phase advance per sample.
fn blep(phase: f32, step: f32) -> f32 {
    if phase < step {
        let t = phase / step;
        2.0 * t - t * t - 1.0
    } else if phase > 1.0 - step {
        let t = (phase - 1.0) / step;
        t * t + 2.0 * t + 1.0
    } else {
        0.0
    }
}

fn sample(shape: usize, phase: f32, step: f32) -> f32 {
    match shape {
        0 => (phase * TAU).sin(),
        1 => 2.0 * phase - 1.0 - blep(phase, step),
        2 => {
            let naive = if phase < 0.5 { 1.0 } else { -1.0 };
            naive + blep(phase, step) - blep((phase + 0.5).fract(), step)
        }
        _ => 4.0 * (phase - 0.5).abs() - 1.0,
    }
}

impl Oscillator for BasicOsc {
    fn reset(&mut self, phase: f32) {
        self.phase = phase.rem_euclid(1.0);
    }

    fn process(&mut self, out: &mut [f32], params: ParamBlock, cx: &BlockCtx) {
        let note =
            cx.note + 12.0 * params.get(OCTAVE) + params.get(SEMI) + params.get(FINE) / 100.0;
        // Above about 0.45 cycles per sample there is nothing left to play.
        let step = (tern_dsp::note_to_hz(note) / cx.sample_rate).min(0.45);
        let shape = params.get(SHAPE) as usize;
        for value in out {
            *value = sample(shape, self.phase, step);
            self.phase += step;
            self.phase -= self.phase.floor();
        }
    }
}
