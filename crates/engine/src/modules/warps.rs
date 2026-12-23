//! Warps bend an oscillator's waveform. Adding one: a type here that implements [`Warp`], and
//! one line in the list at the bottom. The list's order is stored in Live sets, so only append.
//!
//! `amount` is 0..1 for each sample of the chunk. `modulator` is the output of the sound source
//! the oscillator chose.

/// Calls happen once per chunk per voice, never per sample.
pub trait Warp: Sync {
    /// How many times faster than normal the waveform can be read, to pick band-limited copies.
    fn rate(&self, _amount: f32) -> f32 {
        1.0
    }

    /// Without a modulator such a warp does nothing at all.
    fn needs_modulator(&self) -> bool {
        false
    }

    /// Changes where in the cycle each sample is read. Phases stay in 0..1.
    fn phases(&self, _phases: &mut [f32], _amount: &[f32], _modulator: &[f32]) {}

    /// Changes the samples that were read.
    fn samples(&self, _samples: &mut [f32], _amount: &[f32], _modulator: &[f32]) {}
}

fn each(phases: &mut [f32], amount: &[f32], change: impl Fn(f32, f32) -> f32) {
    for (phase, amount) in phases.iter_mut().zip(amount) {
        *phase = change(*phase, *amount);
    }
}

struct Off;
impl Warp for Off {}

/// Restarts the cycle up to eight times per period.
struct HardSync;
impl Warp for HardSync {
    fn rate(&self, amount: f32) -> f32 {
        1.0 + 7.0 * amount
    }

    fn phases(&self, phases: &mut [f32], amount: &[f32], _: &[f32]) {
        each(phases, amount, |p, a| (p * (1.0 + 7.0 * a)).fract());
    }
}

/// Pushes the waveform toward the middle of the cycle, or away from it.
fn bend(phase: f32, power: f32) -> f32 {
    let t = 2.0 * phase - 1.0;
    0.5 + 0.5 * t.abs().powf(power).copysign(t)
}

struct BendOut;
impl Warp for BendOut {
    fn rate(&self, amount: f32) -> f32 {
        1.0 + 3.0 * amount
    }

    fn phases(&self, phases: &mut [f32], amount: &[f32], _: &[f32]) {
        each(phases, amount, |p, a| bend(p, 1.0 + 3.0 * a));
    }
}

struct BendIn;
impl Warp for BendIn {
    fn rate(&self, amount: f32) -> f32 {
        1.0 + 3.0 * amount
    }

    fn phases(&self, phases: &mut [f32], amount: &[f32], _: &[f32]) {
        each(phases, amount, |p, a| bend(p, 1.0 / (1.0 + 3.0 * a)));
    }
}

/// Squeezes the cycle into the first part of the period and holds its end.
struct Pwm;
impl Warp for Pwm {
    fn rate(&self, amount: f32) -> f32 {
        1.0 / (1.0 - 0.9 * amount)
    }

    fn phases(&self, phases: &mut [f32], amount: &[f32], _: &[f32]) {
        each(phases, amount, |p, a| (p / (1.0 - 0.9 * a)).min(1.0));
    }
}

/// Moves the middle of the cycle later.
struct Asym;
impl Warp for Asym {
    fn rate(&self, amount: f32) -> f32 {
        0.5 / (0.5 - 0.45 * amount)
    }

    fn phases(&self, phases: &mut [f32], amount: &[f32], _: &[f32]) {
        each(phases, amount, |p, a| {
            let middle = 0.5 + 0.45 * a;
            if p < middle {
                0.5 * p / middle
            } else {
                0.5 + 0.5 * (p - middle) / (1.0 - middle)
            }
        });
    }
}

/// Plays the cycle forwards and then backwards. The amount moves the turning point.
struct Mirror;
impl Warp for Mirror {
    fn rate(&self, amount: f32) -> f32 {
        1.0 / (0.5 - 0.45 * amount)
    }

    fn phases(&self, phases: &mut [f32], amount: &[f32], _: &[f32]) {
        each(phases, amount, |p, a| {
            let turn = 0.5 + 0.45 * a;
            if p < turn {
                p / turn
            } else {
                (1.0 - p) / (1.0 - turn)
            }
        });
    }
}

struct Fm;
impl Warp for Fm {
    fn needs_modulator(&self) -> bool {
        true
    }

    fn rate(&self, amount: f32) -> f32 {
        1.0 + 4.0 * amount
    }

    fn phases(&self, phases: &mut [f32], amount: &[f32], modulator: &[f32]) {
        for ((p, a), m) in phases.iter_mut().zip(amount).zip(modulator) {
            let moved = *p + a * m;
            *p = moved - moved.floor();
        }
    }
}

/// Multiplies by the modulator, moved up to 0..1.
struct Am;
impl Warp for Am {
    fn needs_modulator(&self) -> bool {
        true
    }

    fn samples(&self, samples: &mut [f32], amount: &[f32], modulator: &[f32]) {
        for ((s, a), m) in samples.iter_mut().zip(amount).zip(modulator) {
            *s *= 1.0 - a + a * (0.5 + 0.5 * m);
        }
    }
}

/// Multiplies by the modulator.
struct Rm;
impl Warp for Rm {
    fn needs_modulator(&self) -> bool {
        true
    }

    fn samples(&self, samples: &mut [f32], amount: &[f32], modulator: &[f32]) {
        for ((s, a), m) in samples.iter_mut().zip(amount).zip(modulator) {
            *s *= 1.0 - a + a * m;
        }
    }
}

macro_rules! warps {
    ($($name:literal => $warp:ident,)*) => {
        pub const NAMES: &[&str] = &[$($name),*];
        pub static WARPS: &[&dyn Warp] = &[$(&$warp),*];
    };
}

warps! {
    "Off" => Off,
    "Sync" => HardSync,
    "Bend +" => BendOut,
    "Bend -" => BendIn,
    "PWM" => Pwm,
    "Asym" => Asym,
    "Mirror" => Mirror,
    "FM" => Fm,
    "AM" => Am,
    "RM" => Rm,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_warp_keeps_phases_and_samples_in_range() {
        for (warp, name) in WARPS.iter().zip(NAMES) {
            for amount in [0.0, 0.3, 1.0] {
                for modulator in [-1.0, 0.0, 1.0] {
                    let mut phases: [f32; 32] = std::array::from_fn(|i| i as f32 / 31.5);
                    warp.phases(&mut phases, &[amount; 32], &[modulator; 32]);
                    let ok = phases.iter().all(|p| (0.0..=1.0).contains(p));
                    assert!(ok, "{name} at {amount}: {phases:?}");
                    let mut samples = [1.0, -1.0];
                    warp.samples(&mut samples, &[amount; 2], &[modulator; 2]);
                    assert!(
                        samples.iter().all(|s| s.abs() <= 1.0),
                        "{name}: {samples:?}"
                    );
                }
            }
            assert!(warp.rate(0.0) >= 1.0 && warp.rate(1.0) < 25.0, "{name}");
        }
    }

    #[test]
    fn no_amount_changes_nothing() {
        for (warp, name) in WARPS.iter().zip(NAMES) {
            let original: [f32; 32] = std::array::from_fn(|i| i as f32 / 33.0);
            let mut phases = original;
            warp.phases(&mut phases, &[0.0; 32], &[1.0; 32]);
            // Mirror always folds the cycle.
            if *name != "Mirror" {
                for (a, b) in phases.iter().zip(&original) {
                    assert!((a - b).abs() < 1e-6, "{name}: {a} {b}");
                }
            }
        }
    }
}
