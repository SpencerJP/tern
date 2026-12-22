//! A low shelf, a bell and a high shelf.

use tern_dsp::{EqBand, EqCoefficients, EqKind};

use crate::{
    module::{Effect, FxCtx, ParamBlock, fx_mix, fx_on, number},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const LOW_FREQUENCY: usize = 2;
const LOW_GAIN: usize = 3;
const MID_FREQUENCY: usize = 4;
const MID_GAIN: usize = 5;
const MID_Q: usize = 6;
const HIGH_FREQUENCY: usize = 7;
const HIGH_GAIN: usize = 8;

const fn frequency(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    let range = Range::Skewed {
        min: 20.0,
        max: 20_000.0,
        factor: 0.23,
    };
    number(id, name, range, default, Unit::Hz)
}

const fn gain(id: &'static str, name: &'static str) -> ParamDesc {
    let range = Range::Linear {
        min: -18.0,
        max: 18.0,
    };
    number(id, name, range, 0.0, Unit::Db)
}

const PARAMS: &[ParamDesc] = &[
    fx_on(),
    fx_mix(100.0),
    frequency("low.frequency", "Low Freq", 120.0),
    gain("low.gain", "Low Gain"),
    frequency("mid.frequency", "Mid Freq", 1000.0),
    gain("mid.gain", "Mid Gain"),
    number(
        "mid.q",
        "Mid Q",
        Range::Skewed {
            min: 0.2,
            max: 10.0,
            factor: 0.4,
        },
        1.0,
        Unit::None,
    ),
    frequency("high.frequency", "High Freq", 6000.0),
    gain("high.gain", "High Gain"),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Effect,
    id: "fx.eq",
    name: "EQ",
    slots: 1,
    numbered: false,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::Effect(|| Box::<Eq>::default(), 8),
};

#[derive(Default)]
struct Eq {
    bands: [[EqBand; 3]; 2],
    sample_rate: f32,
}

impl Effect for Eq {
    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.reset();
    }

    fn reset(&mut self) {
        self.bands = Default::default();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, _cx: &FxCtx) {
        // The knobs are already smoothed, and a chunk is short.
        let band = |kind, frequency: usize, q: f32, gain: usize| {
            let frequency = params.get(frequency) / self.sample_rate;
            EqCoefficients::new(kind, frequency, q, params.get(gain))
        };
        let coefficients = [
            band(EqKind::LowShelf, LOW_FREQUENCY, 0.707, LOW_GAIN),
            band(EqKind::Bell, MID_FREQUENCY, params.get(MID_Q), MID_GAIN),
            band(EqKind::HighShelf, HIGH_FREQUENCY, 0.707, HIGH_GAIN),
        ];
        for (bands, audio) in self.bands.iter_mut().zip([left, right]) {
            for sample in audio.iter_mut() {
                for (band, c) in bands.iter_mut().zip(&coefficients) {
                    *sample = band.step(c, *sample);
                }
            }
        }
    }

    fn tail_seconds(&self, _params: ParamBlock) -> f32 {
        0.05
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fx::testing::*;

    #[test]
    fn each_band_changes_its_own_part_of_the_spectrum() {
        let db = |settings: &[(&str, f32)], hz: f32| {
            let [l, _] = run(&DESC, settings, &sine(hz, 0.1, 48_000));
            20.0 * (at(&l[24_000..], hz) / 0.1).log10()
        };
        assert!(db(&[], 500.0).abs() < 0.05);
        assert!((db(&[("low.gain", 12.0)], 30.0) - 12.0).abs() < 0.5);
        assert!(db(&[("low.gain", 12.0)], 5000.0).abs() < 0.2);
        assert!((db(&[("mid.gain", -12.0)], 1000.0) + 12.0).abs() < 0.2);
        assert!((db(&[("high.gain", 9.0)], 18_000.0) - 9.0).abs() < 0.5);
        assert!(db(&[("high.gain", 9.0)], 100.0).abs() < 0.2);
    }
}
