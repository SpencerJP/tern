//! The two voice filters. The designs are in `tern_dsp`.

use tern_dsp::{Filter, FilterKind, FilterSettings, db_to_gain, soft_clip};

use crate::{
    module::{CHUNK, ParamBlock, VoiceFilter, both_ways, number, percent, stepped},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

pub const SLOTS: usize = 2;

pub const ON: usize = 0;
const TYPE: usize = 1;
const CUTOFF: usize = 2;
const RESONANCE: usize = 3;
const DRIVE: usize = 4;
const MIX: usize = 5;
const PAN: usize = 6;
const CHARACTER: usize = 7;

/// In the order of `FilterKind::ALL`. Only add at the end.
pub const TYPES: &[&str] = &[
    "Low 12", "Low 24", "Band 12", "Band 24", "High 12", "High 24", "Notch 12", "Notch 24",
    "Ladder", "Comb", "Formant", "Phaser",
];

const PARAMS: &[ParamDesc] = &[
    // Ramped, so switching a filter does not click.
    ParamDesc {
        smoothing_ms: 5.0,
        ..stepped("on", "On", Range::Bool, 0.0)
    },
    stepped("type", "Type", Range::Choice(TYPES), 0.0),
    number(
        "cutoff",
        "Cutoff",
        Range::Skewed {
            min: 20.0,
            max: 20_000.0,
            factor: 0.23,
        },
        2000.0,
        Unit::Hz,
    ),
    percent("resonance", "Resonance", 10.0),
    percent("drive", "Drive", 0.0),
    percent("mix", "Mix", 100.0),
    both_ways("pan", "Pan", Unit::Percent),
    percent("character", "Character", 50.0),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Filter,
    id: "filter",
    name: "Filter",
    slots: SLOTS,
    numbered: true,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::Filter(|| Box::<VoiceFilters>::default()),
};

/// How many frequencies a response is measured at, spaced evenly by ear from 20 Hz to 20 kHz.
pub const RESPONSE_POINTS: usize = 128;

/// The gain in dB of a filter with these settings, for drawing it. It is measured from the design
/// that makes the sound, by feeding it a click too small to drive it. Not for the audio thread.
pub fn response(kind: f32, cutoff: f32, resonance: f32, character: f32, mix: f32) -> Vec<f32> {
    const RATE: f32 = 48_000.0;
    const CLICK: f32 = 0.01;
    let mut filter = Filter::default();
    filter.prepare(RATE);
    let settings = FilterSettings {
        cutoff: cutoff / RATE,
        resonance: resonance / 100.0,
        character: character / 100.0,
    };
    let kind = FilterKind::ALL
        .get(kind as usize)
        .copied()
        .unwrap_or_default();
    // Its tail fades into numbers too small to matter, which are very slow to work with.
    let _fast = tern_dsp::FlushToZero::enable();
    let mut ring = vec![0.0f32; 16_384];
    ring[0] = CLICK;
    for chunk in ring.chunks_mut(CHUNK) {
        filter.process(kind, chunk, settings, settings);
    }
    // One transform of the whole ring, then read off at each frequency. This is asked for many
    // times a second while a note moves the filter, in the browser on the audio thread.
    let wet = f64::from(mix / 100.0);
    let mut real: Vec<f64> = ring.iter().map(|s| f64::from(*s / CLICK)).collect();
    // Padded with silence, which puts the bins closer together.
    real.resize(ring.len() * 2, 0.0);
    let mut imaginary = vec![0.0; real.len()];
    tern_dsp::fft(&mut real, &mut imaginary);
    (0..RESPONSE_POINTS)
        .map(|point| {
            let hz = 20.0 * 1000.0f32.powf(point as f32 / (RESPONSE_POINTS - 1) as f32);
            let at = f64::from(hz / RATE) * real.len() as f64;
            let (bin, past) = (at as usize, at.fract());
            // Between the two bins as complex numbers, so that a notch still reaches down.
            let between = |values: &[f64]| values[bin] * (1.0 - past) + values[bin + 1] * past;
            let gain = (between(&real) * wet + (1.0 - wet)).hypot(between(&imaginary) * wet);
            (20.0 * gain.max(1e-6).log10()) as f32
        })
        .collect()
}

#[derive(Default)]
struct VoiceFilters {
    sides: [Filter; 2],
    sample_rate: f32,
}

impl VoiceFilter for VoiceFilters {
    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for side in &mut self.sides {
            side.prepare(sample_rate);
        }
    }

    fn reset(&mut self) {
        for side in &mut self.sides {
            side.reset();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock) {
        let len = left.len().min(right.len()).min(CHUNK);
        let settings = |end: bool| {
            let get = |i: usize| {
                let (from, to) = params.ramp(i);
                if end { to } else { from }
            };
            FilterSettings {
                cutoff: get(CUTOFF) / self.sample_rate,
                resonance: get(RESONANCE) / 100.0,
                character: get(CHARACTER) / 100.0,
            }
        };
        let (from, to) = (settings(false), settings(true));
        let kind = FilterKind::ALL.get(params.get(TYPE) as usize);
        let kind = kind.copied().unwrap_or_default();

        // How much of the filtered sound replaces the input, and each side's level.
        let mix = |end: bool| {
            let get = |i: usize| {
                let (a, b) = params.ramp(i);
                if end { b } else { a }
            };
            let wet = get(ON) * get(MIX) / 100.0;
            let pan = get(PAN) / 100.0;
            (wet, [(1.0 - pan).min(1.0), (1.0 + pan).min(1.0)])
        };
        let ((wet_from, side_from), (wet_to, side_to)) = (mix(false), mix(true));
        let drive = params.get(DRIVE) / 100.0;

        for (side, audio) in [left, right].into_iter().enumerate() {
            let audio = &mut audio[..len];
            let mut dry = [0.0; CHUNK];
            dry[..len].copy_from_slice(audio);
            if drive > 0.0 {
                // Serum's drive, measured: up to 24 dB, a little faster at first. The clipped
                // sound is faded in over the first quarter, so the gain allows for that.
                let boost = db_to_gain(33.0 * drive - 9.0 * drive * drive);
                let amount = (drive * 4.0).min(1.0);
                let gain = 1.0 + (boost - 1.0) / amount;
                for sample in audio.iter_mut() {
                    *sample += (soft_clip(*sample * gain) - *sample) * amount;
                }
            }
            self.sides[side].process(kind, audio, from, to);
            for (i, sample) in audio.iter_mut().enumerate() {
                let t = (i + 1) as f32 / len as f32;
                let wet = wet_from + (wet_to - wet_from) * t;
                let level = side_from[side] + (side_to[side] - side_from[side]) * t;
                // The pan only belongs to the filtered sound.
                *sample = dry[i] * (1.0 - wet) + *sample * level * wet;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The measured gain nearest a frequency.
    fn at(response: &[f32], hz: f32) -> f32 {
        let place = (hz / 20.0).ln() / 1000.0f32.ln() * (RESPONSE_POINTS - 1) as f32;
        response[place.round() as usize]
    }

    #[test]
    fn the_picture_of_a_filter_is_what_it_does() {
        let low = response(0.0, 1000.0, 10.0, 50.0, 100.0);
        assert_eq!(low.len(), RESPONSE_POINTS);
        assert!(at(&low, 40.0).abs() < 1.0);
        assert!(at(&low, 10_000.0) < -30.0);
        let ringing = response(0.0, 1000.0, 80.0, 50.0, 100.0);
        assert!(at(&ringing, 1000.0) > at(&low, 1000.0) + 6.0);
        // With nothing of the filtered sound, everything passes.
        let dry = response(0.0, 1000.0, 10.0, 50.0, 0.0);
        assert!(dry.iter().all(|db| db.abs() < 0.01));
        for (kind, name) in TYPES.iter().enumerate() {
            let any = response(kind as f32, 20_000.0, 100.0, 100.0, 100.0);
            assert!(any.iter().all(|db| db.is_finite()), "{name}");
        }
    }
}
