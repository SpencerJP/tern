//! The two voice filters. The designs are in `tern_dsp`.

use tern_dsp::{Filter, FilterKind, FilterSettings, soft_clip};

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
                let gain = 1.0 + 15.0 * drive;
                let amount = (drive * 4.0).min(1.0);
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
