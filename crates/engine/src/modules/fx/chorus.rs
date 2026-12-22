//! Two copies per side, delayed by a slowly changing amount.

use std::f32::consts::TAU;

use tern_dsp::DelayLine;

use crate::{
    module::{Effect, FxCtx, ParamBlock, fx_mix, fx_on, number, percent},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const RATE: usize = 2;
const DEPTH: usize = 3;
const DELAY: usize = 4;
const FEEDBACK: usize = 5;

const LONGEST_SECONDS: f32 = 0.05;

const PARAMS: &[ParamDesc] = &[
    fx_on(),
    fx_mix(50.0),
    number(
        "rate",
        "Rate",
        Range::Skewed {
            min: 0.05,
            max: 8.0,
            factor: 0.4,
        },
        0.6,
        Unit::Hz,
    ),
    percent("depth", "Depth", 50.0),
    number(
        "delay",
        "Delay",
        Range::Linear {
            min: 0.002,
            max: 0.03,
        },
        0.012,
        Unit::Seconds,
    ),
    percent("feedback", "Feedback", 0.0),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Effect,
    id: "fx.chorus",
    name: "Chorus",
    slots: 1,
    numbered: false,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::Effect(|| Box::<Chorus>::default(), 4),
};

#[derive(Default)]
struct Chorus {
    lines: [DelayLine; 2],
    phase: f32,
    sample_rate: f32,
}

impl Effect for Chorus {
    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for line in &mut self.lines {
            line.resize((LONGEST_SECONDS * sample_rate) as usize);
        }
        self.reset();
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(DelayLine::clear);
        self.phase = 0.0;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, _cx: &FxCtx) {
        let rate = self.sample_rate;
        let step = params.get(RATE) / rate;
        let (depth, delay) = (params.ramp(DEPTH), params.ramp(DELAY));
        let feedback = params.get(FEEDBACK) / 100.0 * 0.7;
        let len = left.len().min(right.len());
        for i in 0..len {
            let t = (i + 1) as f32 / len as f32;
            let depth = (depth.0 + (depth.1 - depth.0) * t) / 100.0;
            let delay = delay.0 + (delay.1 - delay.0) * t;
            self.phase = (self.phase + step).fract();
            let sides = [&mut left[i], &mut right[i]];
            for (side, (line, sample)) in self.lines.iter_mut().zip(sides).enumerate() {
                let read = |offset: f32| {
                    let sweep = (TAU * (self.phase + offset)).sin();
                    line.read(delay * (1.0 + 0.6 * depth * sweep) * rate)
                };
                let turn = side as f32 * 0.25;
                let wet = 0.5 * (read(turn) + read(turn + 0.5));
                line.push(*sample + wet * feedback);
                *sample = wet;
            }
        }
    }

    fn tail_seconds(&self, _params: ParamBlock) -> f32 {
        0.3
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fx::testing::*;

    #[test]
    fn a_still_chorus_is_a_delay_and_a_moving_one_is_not() {
        let still = run(&DESC, &[("depth", 0.0), ("delay", 0.01)], &impulse(960));
        assert!((still[0][480] - 1.0).abs() < 0.01, "{}", still[0][480]);
        assert!(rms(&still[0][..470]) < 1e-6);
        let [l, r] = run(&DESC, &[("depth", 100.0)], &sine(440.0, 0.5, 48_000));
        assert!(l.iter().zip(&r).any(|(l, r)| (l - r).abs() > 0.1));
    }
}
