//! Lo-fi: rounds the level to a few bits, and holds each sample to imitate a low sample rate.
//!
//! Neither step is filtered. The stair steps and the frequencies that fold back are the sound.

use crate::{
    module::{Effect, FxCtx, ParamBlock, fx_mix, fx_on, number},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const BITS: usize = 2;
const RATE: usize = 3;

/// At the top of the knob every sample is taken, whatever the host's rate.
const FULL_RATE: f32 = 48_000.0;

const PARAMS: &[ParamDesc] = &[
    fx_on(),
    fx_mix(90.0),
    // Fractions of a bit are allowed, so it sweeps smoothly.
    number(
        "bits",
        "Bits",
        Range::Linear {
            min: 1.0,
            max: 16.0,
        },
        8.0,
        Unit::None,
    ),
    number(
        "rate",
        "Rate",
        Range::Skewed {
            min: 200.0,
            max: FULL_RATE,
            factor: 0.3,
        },
        8_000.0,
        Unit::Hz,
    ),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Effect,
    id: "fx.bitcrush",
    name: "Bitcrush",
    slots: 1,
    numbered: false,
    params: PARAMS,
    first_slot_defaults: &[],
    // Ties go by name, so this runs after Distortion and before Flanger.
    factory: Factory::Effect(|| Box::<Bitcrush>::default(), 2),
};

#[derive(Default)]
struct Bitcrush {
    sample_rate: f32,
    held: [f32; 2],
    /// How far through the current held sample. A new one is taken on reaching 1.
    phase: f32,
}

impl Effect for Bitcrush {
    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.reset();
    }

    fn reset(&mut self) {
        self.held = [0.0; 2];
        // The very first sample is taken.
        self.phase = 1.0;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, _cx: &FxCtx) {
        // The gap between two levels, where full scale runs from -1 to 1.
        let step = |bits: f32| (1.0 - bits).exp2();
        let advance = |rate: f32| {
            if rate >= FULL_RATE {
                1.0
            } else {
                (rate / self.sample_rate).min(1.0)
            }
        };
        let (bits, rate) = (params.ramp(BITS), params.ramp(RATE));
        let (step_from, step_to) = (step(bits.0), step(bits.1));
        let (from, to) = (advance(rate.0), advance(rate.1));
        let len = left.len().min(right.len()) as f32;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let t = (i + 1) as f32 / len;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                self.held = [*l, *r];
            }
            self.phase += from + (to - from) * t;
            // Rounding to the nearest level keeps silence at zero.
            let gap = step_from + (step_to - step_from) * t;
            [*l, *r] = self.held.map(|s| (s / gap).round() * gap);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fx::testing::*;

    #[test]
    fn few_bits_leave_few_levels() {
        let input = sine(100.0, 1.0, 4_800);
        let [l, _] = run(&DESC, &[("bits", 3.0), ("rate", FULL_RATE)], &input);
        let mut levels = l.clone();
        levels.sort_by(f32::total_cmp);
        levels.dedup();
        // -1 to 1 in quarters.
        assert_eq!(levels, [-1.0, -0.75, -0.5, -0.25, 0.0, 0.25, 0.5, 0.75, 1.0]);
        assert!(l.iter().zip(&input).all(|(a, b)| (a - b).abs() <= 0.125 + 1e-6));
    }

    #[test]
    fn a_low_rate_holds_samples_and_folds_high_notes_down() {
        let settings = [("bits", 16.0), ("rate", 8_000.0)];
        let [l, _] = run(&DESC, &settings, &sine(7_000.0, 0.5, 48_000));
        // Six samples of the host's 48 kHz to each one of 8 kHz.
        assert!(l.chunks(6).all(|c| c.iter().all(|s| *s == c[0])));
        // 7 kHz taken 8000 times a second is heard at 1 kHz too.
        assert!(at(&l, 1_000.0) > 0.3, "{}", at(&l, 1_000.0));
    }

    #[test]
    fn the_rate_is_in_hz_whatever_the_host_runs_at() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let input: Vec<f32> = (0..rate as usize).map(|i| i as f32 / rate).collect();
            let settings = [("bits", 16.0), ("rate", 6_000.0)];
            let mut effect = build(&DESC, rate);
            let [l, _] = feed(effect.as_mut(), &values(&DESC, &settings), rate, &input);
            // The input only rises, so every new sample taken is a change.
            let taken = l.windows(2).filter(|w| w[0] != w[1]).count();
            assert!(taken.abs_diff(6_000) <= 2, "{taken} at {rate}");
        }
    }

    #[test]
    fn the_top_of_both_knobs_is_next_to_nothing() {
        let input = sine(1_000.0, 0.5, 9_600);
        let settings = [("bits", 16.0), ("rate", FULL_RATE)];
        let mut effect = build(&DESC, 96_000.0);
        let [l, _] = feed(effect.as_mut(), &values(&DESC, &settings), 96_000.0, &input);
        assert!(l.iter().zip(&input).all(|(a, b)| (a - b).abs() < 2e-5));
    }
}
