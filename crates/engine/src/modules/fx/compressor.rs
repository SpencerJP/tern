//! Turns down whatever is louder than the threshold. No look-ahead, so no latency.
//!
//! Multiband splits the sound in three and works on each part by itself, turning quiet sounds up
//! as well as loud ones down. Its curve was fitted to measurements of Serum's multiband mode, to
//! within about 1 dB. Its threshold works as Serum's does: the lower it is, the less gets lifted and
//! the more gets cut. As in Serum, its attack is fixed and the Attack knob does nothing to it.

use tern_dsp::{Crossover, CrossoverCoefficients, db_to_gain};

use crate::{
    module::{Effect, FxCtx, ParamBlock, fx_mix, fx_on, number, stepped},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const THRESHOLD: usize = 2;
const RATIO: usize = 3;
const ATTACK: usize = 4;
const RELEASE: usize = 5;
const MAKEUP: usize = 6;
const MULTIBAND: usize = 7;
/// The low band's level; the middle and high ones follow it.
const BANDS: usize = 8;

/// Where the bands meet, in Hz.
const SPLITS: [f32; 2] = [90.0, 2_500.0];

/// How long the multiband level is averaged over, before the release.
const AVERAGE: f32 = 0.01;

/// The average lags behind a note starting, so the level is never taken to be less than this much
/// of the sample's own square. A steady tone's peaks stay well under it.
const PEAK_FLOOR: f32 = 0.125;

/// The most the lift for quiet sounds ever adds.
const MOST_LIFT: f32 = 27.8;

/// The most a band is ever turned up, everything included (36 dB), so extreme settings cannot
/// run away.
const MOST_GAIN: f32 = 63.0;

/// Multiband gain in dB for a band at `level` dB (its average, not its peak).
fn band_gain(level: f32, threshold: f32, slope: f32) -> f32 {
    // A rounded corner: nothing on one side of it, a straight line well past the other.
    let soft = |over: f32, knee: f32| {
        if over > 30.0 * knee {
            over
        } else {
            knee * (over / knee).exp().ln_1p()
        }
    };
    let lift = 0.69 * soft(2.336 * threshold + 41.0 - level, 6.0);
    let cut = slope * soft(level - (2.195 * threshold + 46.0), 5.4);
    lift.min(MOST_LIFT) - cut
}

const fn band(id: &'static str, name: &'static str) -> ParamDesc {
    let range = Range::Linear {
        min: -12.0,
        max: 12.0,
    };
    number(id, name, range, 0.0, Unit::Db)
}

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
    // Ramped, so switching does not click.
    ParamDesc {
        smoothing_ms: 20.0,
        ..stepped("multiband", "Multiband", Range::Bool, 0.0)
    },
    band("low", "Low"),
    band("mid", "Mid"),
    band("high", "High"),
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
    splits: CrossoverCoefficients,
    channels: [Crossover; 2],
    /// Each band's mean square, and that followed by attack and release.
    average: [f32; 3],
    followed: [f32; 3],
}

impl Effect for Compressor {
    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        let [lower, upper] = SPLITS.map(|hz| hz / sample_rate);
        self.splits = CrossoverCoefficients::new(lower, upper);
        self.reset();
    }

    fn reset(&mut self) {
        self.level = 0.0;
        self.channels = Default::default();
        self.average = [0.0; 3];
        self.followed = [0.0; 3];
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
        let blend = params.ramp(MULTIBAND);
        let multiband = blend.0 > 0.0 || blend.1 > 0.0;
        if !multiband {
            // Start afresh the next time it is switched on.
            self.channels = Default::default();
            self.average = [0.0; 3];
            self.followed = [0.0; 3];
        }
        let average = follow(AVERAGE);
        let trims: [(f32, f32); 3] = std::array::from_fn(|i| params.ramp(BANDS + i));
        let threshold_db = params.get(THRESHOLD);
        for i in 0..len {
            let t = (i + 1) as f32 / len as f32;
            let dry = [left[i], right[i]];
            // Both sides are turned down together, so the image stays put.
            let peak = left[i].abs().max(right[i].abs());
            let rate = if peak > self.level { attack } else { release };
            self.level += rate * (peak - self.level);
            let out = from + (to - from) * t;
            let mut gain = out;
            if self.level > threshold {
                gain *= (threshold / self.level).powf(slope);
            }
            left[i] *= gain;
            right[i] *= gain;
            if !multiband {
                continue;
            }
            let split = [0, 1].map(|c| self.channels[c].step(&self.splits, dry[c]));
            let mut wet = [0.0; 2];
            for (band, (from, to)) in trims.into_iter().enumerate() {
                let [l, r] = [split[0][band], split[1][band]];
                let square = (l * l).max(r * r);
                self.average[band] += average * (square - self.average[band]);
                let target = self.average[band].max(PEAK_FLOOR * square);
                // Rises at once: the lift is at its most during silence, and a slow attack
                // would leave it on as a note starts.
                if target > self.followed[band] {
                    self.followed[band] = target;
                } else {
                    self.followed[band] += release * (target - self.followed[band]);
                }
                // The floor keeps silence from being the logarithm of nothing.
                let level = 10.0 * (self.followed[band] + 1e-12).log10();
                let trim = from + (to - from) * t;
                let gain = db_to_gain(band_gain(level, threshold_db, slope) + trim).min(MOST_GAIN / out);
                wet[0] += l * gain;
                wet[1] += r * gain;
            }
            let amount = blend.0 + (blend.1 - blend.0) * t;
            left[i] += amount * (wet[0] * out - left[i]);
            right[i] += amount * (wet[1] * out - right[i]);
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

    const MULTI: [(&str, f32); 4] = [
        ("multiband", 1.0),
        ("threshold", -30.0),
        ("ratio", 20.0),
        ("release", 0.1),
    ];

    /// The level of `hz` once things have settled, with extra settings and other tones mixed in.
    fn out(hz: f32, amplitude: f32, extra: &[(&str, f32)], beside: Option<(f32, f32)>) -> f32 {
        let mut input = sine(hz, amplitude, 48_000);
        if let Some((hz, amplitude)) = beside {
            for (a, b) in input.iter_mut().zip(sine(hz, amplitude, 48_000)) {
                *a += b;
            }
        }
        let settings: Vec<_> = MULTI.iter().chain(extra).copied().collect();
        let [l, _] = run(&DESC, &settings, &input);
        at(&l[24_000..], hz)
    }

    #[test]
    fn multiband_lifts_quiet_sounds_and_holds_back_loud_ones() {
        let gain = |amplitude: f32| 20.0 * (out(600.0, amplitude, &[], None) / amplitude).log10();
        assert!(gain(0.005) > 10.0, "{}", gain(0.005));
        assert!(gain(0.7) < 0.0, "{}", gain(0.7));
        assert_eq!(out(600.0, 0.0, &[], None), 0.0);
    }

    #[test]
    fn a_note_starting_out_of_silence_is_not_blown_up() {
        // The lift for quiet sounds is at its most while there is silence, so it has to come off
        // quickly whatever the Attack knob says, as it does in Serum.
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let mut input = sine(440.0, 0.3, rate as usize);
            input[..rate as usize / 2].fill(0.0);
            let settings = [("multiband", 1.0), ("threshold", -30.0), ("ratio", 20.0), ("attack", 0.2)];
            let mut effect = build(&DESC, rate);
            let [l, _] = feed(effect.as_mut(), &values(&DESC, &settings), rate, &input);
            let peak = |from: f32, to: f32| {
                let range = (from * rate) as usize..(to * rate) as usize;
                l[range].iter().fold(0.0f32, |p, s| p.max(s.abs()))
            };
            let over = 20.0 * (peak(0.5, 0.6) / peak(0.9, 1.0)).log10();
            assert!(over < 6.0, "{over} dB over at {rate}");
        }
    }

    #[test]
    fn a_loud_bass_does_not_duck_the_top() {
        let alone = out(8_000.0, 0.02, &[], None);
        let beside = out(8_000.0, 0.02, &[], Some((40.0, 0.7)));
        assert!((beside / alone - 1.0).abs() < 0.1, "{alone} {beside}");
    }

    #[test]
    fn each_band_has_its_own_level() {
        for (band, hz, other) in [("low", 25.0, 600.0), ("mid", 600.0, 15_000.0), ("high", 12_000.0, 25.0)] {
            let change = |hz| 20.0 * (out(hz, 0.05, &[(band, 6.0)], None) / out(hz, 0.05, &[], None)).log10();
            // A little leaks into the next band and is lifted there, hence half a dB.
            assert!((change(hz) - 6.0).abs() < 0.5, "{band}: {}", change(hz));
            assert!(change(other).abs() < 0.3, "{band} at {other}: {}", change(other));
        }
    }
}
