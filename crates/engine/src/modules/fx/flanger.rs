//! A very short delay that sweeps, fed back into itself: a comb whose teeth move.

use std::f32::consts::TAU;

use tern_dsp::DelayLine;

use crate::{
    module::{Effect, FxCtx, ParamBlock, both_ways, fx_mix, fx_on, number, percent},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const RATE: usize = 2;
const DEPTH: usize = 3;
const FEEDBACK: usize = 4;

const LONGEST_SECONDS: f32 = 0.012;

const PARAMS: &[ParamDesc] = &[
    fx_on(),
    // Half and half is the strongest comb, and `process` only makes the delayed half.
    fx_mix(50.0),
    number(
        "rate",
        "Rate",
        Range::Skewed {
            min: 0.02,
            max: 10.0,
            factor: 0.35,
        },
        0.25,
        Unit::Hz,
    ),
    percent("depth", "Depth", 70.0),
    both_ways("feedback", "Feedback", Unit::Percent),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Effect,
    id: "fx.flanger",
    name: "Flanger",
    slots: 1,
    numbered: false,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::Effect(|| Box::<Flanger>::default(), 2),
};

#[derive(Default)]
struct Flanger {
    lines: [DelayLine; 2],
    phase: f32,
    sample_rate: f32,
}

impl Effect for Flanger {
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
        let (depth, feedback) = (params.ramp(DEPTH), params.ramp(FEEDBACK));
        let len = left.len().min(right.len());
        for i in 0..len {
            let t = (i + 1) as f32 / len as f32;
            let lerp = |r: (f32, f32)| (r.0 + (r.1 - r.0) * t) / 100.0;
            let (depth, feedback) = (lerp(depth), lerp(feedback) * 0.9);
            self.phase = (self.phase + step).fract();
            let sides = [&mut left[i], &mut right[i]];
            for (side, (line, sample)) in self.lines.iter_mut().zip(sides).enumerate() {
                // The sides sweep a quarter of a turn apart.
                let sweep = 0.5 + 0.5 * (TAU * (self.phase + side as f32 * 0.25)).sin();
                let delayed = line.read((0.0005 + 0.009 * depth * sweep) * rate);
                line.push(*sample + delayed * feedback);
                *sample = delayed * (1.0 - 0.5 * feedback.abs());
            }
        }
    }

    fn tail_seconds(&self, _params: ParamBlock) -> f32 {
        0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fx::testing::*;

    #[test]
    fn a_still_flanger_is_a_comb() {
        // With no sweep the delay is 0.5 ms: mixed with the input, 1 kHz cancels and 2 kHz adds.
        let level = |hz: f32| {
            let input = sine(hz, 0.5, 9600);
            let [l, _] = run(&DESC, &[("depth", 0.0)], &input);
            let mixed: Vec<f32> = l.iter().zip(&input).map(|(w, d)| 0.5 * (w + d)).collect();
            rms(&mixed[4800..])
        };
        assert!(level(1000.0) < 0.01, "{}", level(1000.0));
        assert!(level(2000.0) > 0.3);
    }
}
