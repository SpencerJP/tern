//! Waveshaping, run at a higher sample rate so the new harmonics do not fold back.

use tern_dsp::{HalfBand, MorphCoefficients, MorphFilter, db_to_gain, soft_clip};

use crate::{
    module::{Effect, FxCtx, ParamBlock, fx_mix, fx_on, number, percent, stepped},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const TYPE: usize = 2;
const DRIVE: usize = 3;
const TONE: usize = 4;
const OUTPUT: usize = 5;
const OVERSAMPLE: usize = 6;
const FILTER: usize = 7;
const CUTOFF: usize = 8;
const MORPH: usize = 9;
const RESONANCE: usize = 10;

/// Only add at the end.
pub const TYPES: &[&str] = &["Soft", "Hard", "Fold", "Tube"];
pub const OVERSAMPLING: &[&str] = &["Off", "2x", "4x"];
/// Where the filter sits: before the shaping or after it.
pub const PLACES: &[&str] = &["Off", "Pre", "Post"];

const PARAMS: &[ParamDesc] = &[
    fx_on(),
    fx_mix(100.0),
    stepped("type", "Type", Range::Choice(TYPES), 0.0),
    percent("drive", "Drive", 40.0),
    number(
        "tone",
        "Tone",
        Range::Skewed {
            min: 200.0,
            max: 20_000.0,
            factor: 0.3,
        },
        20_000.0,
        Unit::Hz,
    ),
    number(
        "output",
        "Output",
        Range::Linear {
            min: -24.0,
            max: 12.0,
        },
        -6.0,
        Unit::Db,
    ),
    stepped("oversample", "Oversample", Range::Choice(OVERSAMPLING), 1.0),
    stepped("filter", "Filter", Range::Choice(PLACES), 0.0),
    number(
        "cutoff",
        "Cutoff",
        Range::Skewed {
            min: 20.0,
            max: 20_000.0,
            factor: 0.25,
        },
        330.0,
        Unit::Hz,
    ),
    // Low-pass at 0, band-pass in the middle, high-pass at 100.
    percent("morph", "Morph", 0.0),
    percent("resonance", "Resonance", 50.0),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Effect,
    id: "fx.distortion",
    name: "Distortion",
    slots: 1,
    numbered: false,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::Effect(|| Box::<Distortion>::default(), 1),
};

#[derive(Default)]
struct Side {
    up: [HalfBand; 2],
    down: [HalfBand; 2],
    /// Removes the offset the lopsided shape leaves.
    dc_in: f32,
    dc_out: f32,
    tone: f32,
    filter: MorphFilter,
}

#[derive(Default)]
struct Distortion {
    sides: [Side; 2],
    sample_rate: f32,
}

/// The filter's Q for a resonance knob from 0 to 1: about 0.7 to 7, as measured in Serum.
fn q(resonance: f32) -> f32 {
    0.72 * 10f32.powf(resonance.clamp(0.0, 1.0).powf(1.4))
}

fn shape(kind: usize, x: f32) -> f32 {
    match kind {
        1 => x.clamp(-1.0, 1.0),
        // A sine folds back instead of flattening.
        2 => (x * std::f32::consts::FRAC_PI_2).sin(),
        3 => soft_clip(x + 0.4) - soft_clip(0.4),
        _ => soft_clip(x),
    }
}

impl Effect for Distortion {
    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.reset();
    }

    fn reset(&mut self) {
        self.sides = Default::default();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, _cx: &FxCtx) {
        let kind = params.get(TYPE) as usize;
        let factor = params.get(OVERSAMPLE) as usize;
        // 0 to 36 dB into the shape.
        let (drive, output) = (params.ramp(DRIVE), params.ramp(OUTPUT));
        let gain_from = db_to_gain(drive.0 * 0.36);
        let gain_to = db_to_gain(drive.1 * 0.36);
        let (out_from, out_to) = (db_to_gain(output.0), db_to_gain(output.1));
        let cutoff = params.get(TONE);
        let open = cutoff >= 20_000.0;
        let tone = 1.0 - (-std::f32::consts::TAU * cutoff / self.sample_rate).exp();
        let len = left.len() as f32;
        let place = params.get(FILTER) as usize;
        let morph = params.ramp(MORPH);
        let coefficients = MorphCoefficients::new(
            params.get(CUTOFF) / self.sample_rate,
            q(params.get(RESONANCE) / 100.0),
        );
        for (side, audio) in self.sides.iter_mut().zip([left, right]) {
            for (i, sample) in audio.iter_mut().enumerate() {
                let t = (i + 1) as f32 / len;
                let gain = gain_from + (gain_to - gain_from) * t;
                let run = |x: f32| shape(kind, x * gain);
                let morph = (morph.0 + (morph.1 - morph.0) * t) / 100.0;
                if place == 1 {
                    *sample = side.filter.step(&coefficients, morph, *sample);
                }
                let shaped = match factor {
                    0 => run(*sample),
                    1 => {
                        let two = side.up[0].up(*sample);
                        side.down[0].down(two.map(run))
                    }
                    _ => {
                        let two = side.up[0].up(*sample).map(|x| {
                            let four = side.up[1].up(x);
                            side.down[1].down(four.map(run))
                        });
                        side.down[0].down(two)
                    }
                };
                let shaped = if place == 2 {
                    side.filter.step(&coefficients, morph, shaped)
                } else {
                    shaped
                };
                side.dc_out = shaped - side.dc_in + 0.999 * side.dc_out;
                side.dc_in = shaped;
                side.tone += tone.min(1.0) * (side.dc_out - side.tone);
                let filtered = if open { side.dc_out } else { side.tone };
                *sample = filtered * (out_from + (out_to - out_from) * t);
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
    fn adds_harmonics_and_oversampling_stops_them_folding_back() {
        let input = sine(5_000.0, 0.8, 48_000);
        let wet = |over: f32| {
            let settings = [("type", 1.0), ("drive", 80.0), ("oversample", over)];
            let [left, _] = run(&DESC, &settings, &input);
            left[24_000..].to_vec()
        };
        // The third harmonic is real. The ninth, at 45 kHz, would fold back to 3 kHz.
        let (plain, four) = (wet(0.0), wet(2.0));
        assert!(at(&plain, 15_000.0) > 0.05);
        assert!(
            at(&four, 3_000.0) < at(&plain, 3_000.0) / 5.0,
            "{} {}",
            at(&four, 3_000.0),
            at(&plain, 3_000.0)
        );
    }

    #[test]
    fn its_filter_slides_from_low_to_band_to_high_pass() {
        // Little drive and a quiet input, so the shape hardly bends it.
        let level = |place: f32, morph: f32, hz: f32| {
            let settings = [
                ("type", 1.0),
                ("drive", 0.0),
                ("output", 0.0),
                ("filter", place),
                ("cutoff", 1_000.0),
                ("morph", morph),
                ("resonance", 0.0),
            ];
            let [left, _] = run(&DESC, &settings, &sine(hz, 0.2, 48_000));
            20.0 * (at(&left[24_000..], hz) / 0.2).log10()
        };
        for place in [1.0, 2.0] {
            assert!(level(place, 0.0, 100.0).abs() < 1.0);
            assert!(level(place, 0.0, 10_000.0) < -35.0);
            assert!(level(place, 100.0, 100.0) < -35.0);
            assert!(level(place, 100.0, 10_000.0).abs() < 1.0);
            assert!(level(place, 50.0, 100.0) < -17.0 && level(place, 50.0, 10_000.0) < -17.0);
        }
        assert!(level(0.0, 0.0, 10_000.0).abs() < 1.0, "off leaves the sound alone");
    }
}
