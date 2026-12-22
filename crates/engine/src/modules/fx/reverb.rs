//! A room: eight delay lines feeding each other through a matrix that keeps the energy, after
//! four short allpasses that smear the attack.

use std::f32::consts::TAU;

use tern_dsp::DelayLine;

use crate::{
    module::{Effect, FxCtx, ParamBlock, fx_mix, fx_on, number, percent},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const SIZE: usize = 2;
const DECAY: usize = 3;
const DAMPING: usize = 4;
const PREDELAY: usize = 5;
const WIDTH: usize = 6;

const LINES: usize = 8;
/// Line lengths in seconds at full size, spread so their echoes do not pile up.
const LENGTHS: [f32; LINES] = [
    0.0297, 0.0371, 0.0411, 0.0437, 0.0533, 0.0617, 0.0719, 0.0797,
];
const SMEAR: [f32; 4] = [0.0047, 0.0036, 0.0127, 0.0093];
const LONGEST_PREDELAY: f32 = 0.25;

const PARAMS: &[ParamDesc] = &[
    fx_on(),
    fx_mix(25.0),
    percent("size", "Size", 60.0),
    number(
        "decay",
        "Decay",
        Range::Skewed {
            min: 0.1,
            max: 20.0,
            factor: 0.35,
        },
        2.0,
        Unit::Seconds,
    ),
    number(
        "damping",
        "Damping",
        Range::Skewed {
            min: 500.0,
            max: 20_000.0,
            factor: 0.35,
        },
        6_000.0,
        Unit::Hz,
    ),
    number(
        "predelay",
        "Pre-delay",
        Range::Linear {
            min: 0.0,
            max: LONGEST_PREDELAY,
        },
        0.01,
        Unit::Seconds,
    ),
    percent("width", "Width", 100.0),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Effect,
    id: "fx.reverb",
    name: "Reverb",
    slots: 1,
    numbered: false,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::Effect(|| Box::<Reverb>::default(), 7),
};

#[derive(Default)]
struct Reverb {
    before: DelayLine,
    smear: [DelayLine; 4],
    lines: [DelayLine; LINES],
    damped: [f32; LINES],
    /// The size in use, which slides to a new one.
    scale: f32,
    sample_rate: f32,
}

impl Effect for Reverb {
    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        let samples = |seconds: f32| (seconds * sample_rate) as usize + 1;
        self.before.resize(samples(LONGEST_PREDELAY));
        for (line, seconds) in self.smear.iter_mut().zip(SMEAR) {
            line.resize(samples(seconds));
        }
        for (line, seconds) in self.lines.iter_mut().zip(LENGTHS) {
            line.resize(samples(seconds));
        }
        self.reset();
    }

    fn reset(&mut self) {
        self.before.clear();
        self.smear.iter_mut().for_each(DelayLine::clear);
        self.lines.iter_mut().for_each(DelayLine::clear);
        self.damped = [0.0; LINES];
        self.scale = 0.0;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, _cx: &FxCtx) {
        let rate = self.sample_rate;
        let target = 0.25 + 0.75 * params.get(SIZE) / 100.0;
        if self.scale == 0.0 {
            self.scale = target;
        }
        let slide = 1.0 - (-1.0 / (0.1 * rate)).exp();
        let decay = params.get(DECAY).max(0.05);
        let damp = (1.0 - (-TAU * params.get(DAMPING) / rate).exp()).min(1.0);
        let predelay = 1.0 + params.get(PREDELAY) * rate;
        let width = params.get(WIDTH) / 100.0;
        // Each pass through a line loses enough to reach -60 dB after `decay`.
        let keep: [f32; LINES] =
            std::array::from_fn(|i| (-6.9 * LENGTHS[i] * self.scale / decay).exp());
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.scale += slide * (target - self.scale);
            self.before.push(0.5 * (*l + *r));
            let mut input = self.before.read(predelay);
            for (line, seconds) in self.smear.iter_mut().zip(SMEAR) {
                let delayed = line.read(seconds * rate);
                let fed = input + 0.6 * delayed;
                line.push(fed);
                input = delayed - 0.6 * fed;
            }
            let mut out = [0.0; LINES];
            for (i, out) in out.iter_mut().enumerate() {
                *out = self.lines[i].read(LENGTHS[i] * self.scale * rate);
                self.damped[i] += damp * (*out - self.damped[i]);
            }
            // A Householder reflection: each line gets itself less a share of the total.
            let share = self.damped.iter().sum::<f32>() * 2.0 / LINES as f32;
            for ((line, damped), keep) in self.lines.iter_mut().zip(self.damped).zip(keep) {
                line.push(input + (damped - share) * keep);
            }
            // Different signs on each side make the two unalike.
            let (mut a, mut b) = (0.0, 0.0);
            for (i, sample) in out.iter().enumerate() {
                a += if i % 2 == 0 { *sample } else { -*sample };
                b += if i % 4 < 2 { *sample } else { -*sample };
            }
            let (a, b) = (a * 0.35, b * 0.35);
            let middle = 0.5 * (a + b);
            *l = middle + (a - middle) * width;
            *r = middle + (b - middle) * width;
        }
    }

    fn tail_seconds(&self, params: ParamBlock) -> f32 {
        params.get(DECAY) + params.get(PREDELAY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fx::testing::*;

    #[test]
    fn the_tail_dies_away_in_about_the_decay_time() {
        let fall = |decay: f32| {
            let settings = [("decay", decay), ("damping", 20_000.0)];
            let [l, _] = run(&DESC, &settings, &impulse(96_000));
            let early = rms(&l[2400..7200]);
            let late = rms(&l[50_400..55_200]);
            20.0 * (late / early).log10()
        };
        // One second after the start: 60 dB per decay time.
        assert!((fall(2.0) + 30.0).abs() < 8.0, "{}", fall(2.0));
        assert!(fall(0.5) < -80.0, "{}", fall(0.5));
    }
}
