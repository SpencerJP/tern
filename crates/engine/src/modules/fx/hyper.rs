//! Hyper and dimension: several detuned copies around each side, so one voice sounds like many.

use std::f32::consts::TAU;

use tern_dsp::DelayLine;

use crate::{
    module::{Effect, FxCtx, ParamBlock, fx_mix, fx_on, number, percent},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const RATE: usize = 2;
const DETUNE: usize = 3;
const SIZE: usize = 4;
const WIDTH: usize = 5;

const VOICES: usize = 4;
const LONGEST_SECONDS: f32 = 0.06;

const PARAMS: &[ParamDesc] = &[
    fx_on(),
    fx_mix(50.0),
    number(
        "rate",
        "Rate",
        Range::Skewed {
            min: 0.05,
            max: 10.0,
            factor: 0.4,
        },
        0.8,
        Unit::Hz,
    ),
    percent("detune", "Detune", 40.0),
    percent("size", "Size", 50.0),
    percent("width", "Width", 100.0),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Effect,
    id: "fx.hyper",
    name: "Hyper",
    slots: 1,
    numbered: false,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::Effect(|| Box::<Hyper>::default(), 0),
};

#[derive(Default)]
struct Hyper {
    lines: [DelayLine; 2],
    phase: f32,
    sample_rate: f32,
}

impl Effect for Hyper {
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
        let (size, detune, width) = (params.ramp(SIZE), params.ramp(DETUNE), params.ramp(WIDTH));
        let len = left.len().min(right.len());
        for i in 0..len {
            let t = (i + 1) as f32 / len as f32;
            let lerp = |r: (f32, f32)| (r.0 + (r.1 - r.0) * t) / 100.0;
            let (size, detune, width) = (lerp(size), lerp(detune), lerp(width));
            self.phase = (self.phase + step).fract();
            self.lines[0].push(left[i]);
            self.lines[1].push(right[i]);
            let mut wet = [0.0; 2];
            for (side, (line, out)) in self.lines.iter().zip(&mut wet).enumerate() {
                for voice in 0..VOICES {
                    let turn = (voice * 2 + side) as f32 / (VOICES * 2) as f32;
                    let base = 0.004 + 0.022 * size * (voice as f32 + 1.0) / VOICES as f32;
                    let swing = 0.003 * detune * (TAU * (self.phase + turn)).sin();
                    *out += line.read((base + swing) * rate);
                }
                *out /= VOICES as f32;
            }
            let middle = 0.5 * (wet[0] + wet[1]);
            left[i] = middle + (wet[0] - middle) * width;
            right[i] = middle + (wet[1] - middle) * width;
        }
    }

    fn tail_seconds(&self, _params: ParamBlock) -> f32 {
        LONGEST_SECONDS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fx::testing::*;

    #[test]
    fn a_mono_sound_comes_out_wide() {
        let input = sine(440.0, 0.5, 48_000);
        let difference = |width: f32| {
            let [l, r] = run(&DESC, &[("width", width)], &input);
            let side: Vec<f32> = l.iter().zip(&r).map(|(l, r)| l - r).collect();
            rms(&side[4800..])
        };
        assert!(difference(100.0) > 0.05);
        assert!(difference(0.0) < 1e-6);
    }
}
