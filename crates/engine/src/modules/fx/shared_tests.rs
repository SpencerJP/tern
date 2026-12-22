//! What every effect must do. New ones are covered without touching this file.

use tern_dsp::Random;

use super::{EFFECTS, testing::*};
use crate::module::{FX_MIX, FX_ON};

#[test]
fn every_effect_starts_with_on_and_mix_and_is_off_by_default() {
    for desc in EFFECTS {
        assert_eq!(desc.params[FX_ON].id, "on", "{}", desc.id);
        assert_eq!(desc.params[FX_MIX].id, "mix", "{}", desc.id);
        assert_eq!(desc.params[FX_ON].default, 0.0, "{}", desc.id);
        assert!(desc.id.starts_with("fx."), "{}", desc.id);
        for p in desc.params {
            assert_eq!(p.range.clamp(p.default), p.default, "{}.{}", desc.id, p.id);
        }
    }
}

#[test]
fn silence_stays_silent() {
    for desc in EFFECTS {
        for side in run(desc, &[], &vec![0.0; 9600]) {
            assert!(side.iter().all(|s| s.abs() < 1e-6), "{}", desc.id);
        }
    }
}

#[test]
fn random_settings_that_jump_about_stay_finite_and_bounded() {
    let mut random = Random::new(7);
    for desc in EFFECTS {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let mut effect = build(desc, rate);
            let mut values = values(desc, &[]);
            let mut peak = 0.0f32;
            for step in 0..600 {
                for (value, p) in values.iter_mut().zip(desc.params).skip(2) {
                    // Every so often each control jumps, often to one of its ends.
                    if step % 5 == 0 {
                        let position = (random.next_value() * 1.4 - 0.2).clamp(0.0, 1.0);
                        *value = p.range.from_position(position);
                    }
                }
                let noise: Vec<f32> = (0..128).map(|_| random.next_value() - 0.5).collect();
                for side in feed(effect.as_mut(), &values, rate, &noise) {
                    assert!(side.iter().all(|s| s.is_finite()), "{}", desc.id);
                    peak = side.iter().fold(peak, |p, s| p.max(s.abs()));
                }
            }
            // Three overlapping 18 dB boosts on noise come to a few hundred: large, not runaway.
            assert!(peak < 500.0, "{} reached {peak}", desc.id);
        }
    }
}

#[test]
fn reset_forgets_everything() {
    for desc in EFFECTS {
        let mut effect = build(desc, RATE);
        let values = values(desc, &[]);
        feed(effect.as_mut(), &values, RATE, &sine(220.0, 0.8, 48_000));
        effect.reset();
        for side in feed(effect.as_mut(), &values, RATE, &vec![0.0; 48_000]) {
            assert!(side.iter().all(|s| s.abs() < 1e-6), "{}", desc.id);
        }
    }
}
