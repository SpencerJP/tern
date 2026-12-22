//! A plain extra oscillator below the note.

use tern_dsp::{Random, note_to_hz};

use super::tables::tables;
use crate::{
    module::{BlockCtx, Oscillator, ParamBlock, pitch_param, route_param, shared_params, stepped},
    params::{ParamDesc, Range},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const OCTAVE: usize = 5;
const SHAPE: usize = 6;
const PITCH: usize = 8;

/// In the order of the basic table's frames.
const SHAPES: &[&str] = &["Sine", "Saw", "Square", "Triangle"];

const SHARED: [ParamDesc; 5] = shared_params(0.0);

const PARAMS: &[ParamDesc] = &[
    SHARED[0],
    SHARED[1],
    SHARED[2],
    SHARED[3],
    SHARED[4],
    stepped("octave", "Octave", Range::Steps { min: -3, max: 0 }, -1.0),
    stepped("shape", "Shape", Range::Choice(SHAPES), 0.0),
    route_param(),
    pitch_param(),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Osc,
    id: "sub",
    name: "Sub",
    slots: 1,
    numbered: false,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::Osc(|| Box::<Sub>::default()),
};

#[derive(Default)]
struct Sub {
    phase: f32,
}

impl Oscillator for Sub {
    fn reset(&mut self, phase: f32, spread: f32, random: &mut Random) {
        self.phase = (phase + spread * random.next_value()).rem_euclid(1.0);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, cx: &BlockCtx) {
        let note = cx.note + 12.0 * params.get(OCTAVE) + params.get(PITCH);
        let step = (note_to_hz(note) / cx.sample_rate).min(0.45);
        let reader = tables().basic.reader(step);
        let shape = params.get(SHAPE) / (SHAPES.len() - 1) as f32;
        for (l, r) in left.iter_mut().zip(right) {
            *l = reader.sample(self.phase, shape);
            *r = *l;
            self.phase += step;
            self.phase -= self.phase.floor();
        }
    }
}
