//! Turns down whatever is louder than the threshold. No look-ahead, so no latency.

use tern_dsp::db_to_gain;

use crate::{
    module::{Effect, FxCtx, ParamBlock, fx_mix, fx_on, number},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const THRESHOLD: usize = 2;
const RATIO: usize = 3;
const ATTACK: usize = 4;
const RELEASE: usize = 5;
const MAKEUP: usize = 6;

const fn time(id: &'static str, name: &'static str, max: f32, default: f32) -> ParamDesc {
    let range = Range::Skewed {
        min: 0.0005,
        max,
        factor: 0.35,
    };
    number(id, name, range, default, Unit::Seconds)
}

const PARAMS: &[ParamDesc] = &[
    fx_on(),
    fx_mix(100.0),
    number(
        "threshold",
        "Threshold",
        Range::Linear {
            min: -60.0,
            max: 0.0,
        },
        -18.0,
        Unit::Db,
    ),
    number(
        "ratio",
        "Ratio",
        Range::Skewed {
            min: 1.0,
            max: 20.0,
            factor: 0.5,
        },
        4.0,
        Unit::None,
    ),
    time("attack", "Attack", 0.2, 0.005),
    time("release", "Release", 2.0, 0.12),
    number(
        "makeup",
        "Makeup",
        Range::Linear {
            min: 0.0,
            max: 30.0,
        },
        0.0,
        Unit::Db,
    ),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Effect,
    id: "fx.compressor",
    name: "Compressor",
    slots: 1,
    numbered: false,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::Effect(|| Box::<Compressor>::default(), 6),
};

#[derive(Default)]
struct Compressor {
    /// The level being followed.
    level: f32,
    sample_rate: f32,
}

impl Effect for Compressor {
    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.reset();
    }

    fn reset(&mut self) {
        self.level = 0.0;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, _cx: &FxCtx) {
        let follow = |seconds: f32| 1.0 - (-1.0 / (seconds * self.sample_rate)).exp();
        let (attack, release) = (follow(params.get(ATTACK)), follow(params.get(RELEASE)));
        let threshold = db_to_gain(params.get(THRESHOLD));
        // How much of the excess, in dB, is taken away.
        let slope = 1.0 - 1.0 / params.get(RATIO).max(1.0);
        let makeup = params.ramp(MAKEUP);
        let (from, to) = (db_to_gain(makeup.0), db_to_gain(makeup.1));
        let len = left.len().min(right.len());
        for i in 0..len {
            // Both sides are turned down together, so the image stays put.
            let peak = left[i].abs().max(right[i].abs());
            let rate = if peak > self.level { attack } else { release };
            self.level += rate * (peak - self.level);
            let mut gain = from + (to - from) * (i + 1) as f32 / len as f32;
            if self.level > threshold {
                gain *= (threshold / self.level).powf(slope);
            }
            left[i] *= gain;
            right[i] *= gain;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fx::testing::*;

    #[test]
    fn loud_sounds_are_turned_down_and_quiet_ones_left_alone() {
        let settings = [("threshold", -20.0), ("ratio", 10.0), ("release", 1.0)];
        let level = |amplitude: f32| {
            let [l, _] = run(&DESC, &settings, &sine(440.0, amplitude, 48_000));
            l[24_000..].iter().fold(0.0f32, |p, s| p.max(s.abs()))
        };
        assert!((level(0.05) - 0.05).abs() < 0.001);
        // 20 dB over the threshold comes out about 2 dB over.
        assert!(level(1.0) < 0.16 && level(1.0) > 0.11, "{}", level(1.0));
    }
}
