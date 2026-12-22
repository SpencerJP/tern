//! A chain of allpasses that sweeps. Mixed with the input it cuts moving notches.

use std::f32::consts::{PI, TAU};

use crate::{
    module::{CHUNK, Effect, FxCtx, ParamBlock, both_ways, fx_mix, fx_on, number, percent},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const RATE: usize = 2;
const DEPTH: usize = 3;
const FREQUENCY: usize = 4;
const FEEDBACK: usize = 5;

const STAGES: usize = 6;

const PARAMS: &[ParamDesc] = &[
    fx_on(),
    fx_mix(50.0),
    number(
        "rate",
        "Rate",
        Range::Skewed {
            min: 0.02,
            max: 10.0,
            factor: 0.35,
        },
        0.4,
        Unit::Hz,
    ),
    percent("depth", "Depth", 70.0),
    number(
        "frequency",
        "Frequency",
        Range::Skewed {
            min: 50.0,
            max: 8_000.0,
            factor: 0.3,
        },
        700.0,
        Unit::Hz,
    ),
    both_ways("feedback", "Feedback", Unit::Percent),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Effect,
    id: "fx.phaser",
    name: "Phaser",
    slots: 1,
    numbered: false,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::Effect(|| Box::<Phaser>::default(), 3),
};

#[derive(Default, Clone, Copy)]
struct Side {
    stages: [f32; STAGES],
    last: f32,
}

#[derive(Default)]
struct Phaser {
    sides: [Side; 2],
    phase: f32,
    sample_rate: f32,
}

impl Effect for Phaser {
    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.reset();
    }

    fn reset(&mut self) {
        self.sides = Default::default();
        self.phase = 0.0;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, _cx: &FxCtx) {
        let len = left.len().min(right.len());
        let len = len.min(CHUNK);
        let step = params.get(RATE) / self.sample_rate;
        // The sweep at each sample, so it does not matter how the sound is cut into calls.
        let mut phases = [0.0; CHUNK];
        for phase in &mut phases[..len] {
            self.phase = (self.phase + step).fract();
            *phase = self.phase;
        }
        let feedback = params.get(FEEDBACK) / 100.0 * 0.85;
        for (index, (side, audio)) in self.sides.iter_mut().zip([left, right]).enumerate() {
            let depth = 2.0 * params.get(DEPTH) / 100.0;
            for (sample, phase) in audio.iter_mut().zip(phases) {
                let octaves = depth * (TAU * (phase + index as f32 * 0.25)).sin();
                let corner = params.get(FREQUENCY) * octaves.exp2() / self.sample_rate;
                let g = (PI * corner.clamp(0.0005, 0.45)).tan();
                let a = (g - 1.0) / (g + 1.0);
                let mut x = *sample + side.last * feedback;
                for state in &mut side.stages {
                    let out = a * x + *state;
                    *state = x - a * out;
                    x = out;
                }
                side.last = x;
                *sample = x * (1.0 - 0.5 * feedback.abs());
            }
        }
    }

    fn tail_seconds(&self, _params: ParamBlock) -> f32 {
        0.2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fx::testing::*;

    #[test]
    fn a_still_phaser_cuts_notches() {
        // Six equal allpasses turn the phase half a circle at tan(15 degrees) of the corner.
        let settings = [("depth", 0.0), ("frequency", 1000.0)];
        let level = |hz: f32| {
            let input = sine(hz, 0.5, 19_200);
            let [l, _] = run(&DESC, &settings, &input);
            let mixed: Vec<f32> = l.iter().zip(&input).map(|(w, d)| 0.5 * (w + d)).collect();
            rms(&mixed[9600..])
        };
        assert!(level(269.0) < 0.02, "{}", level(269.0));
        assert!(level(1000.0) < 0.02, "{}", level(1000.0));
        assert!(level(20.0) > 0.3);
    }
}
