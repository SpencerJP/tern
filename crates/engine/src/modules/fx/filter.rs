//! One of the voice filter designs, on the whole synth.

use tern_dsp::{Filter, FilterKind, FilterSettings, soft_clip};

use crate::{
    module::{CHUNK, Effect, FxCtx, ParamBlock, fx_mix, fx_on, number, percent, stepped},
    modules::filter::TYPES,
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const TYPE: usize = 2;
const CUTOFF: usize = 3;
const RESONANCE: usize = 4;
const DRIVE: usize = 5;
const CHARACTER: usize = 6;

const PARAMS: &[ParamDesc] = &[
    fx_on(),
    fx_mix(100.0),
    stepped("type", "Type", Range::Choice(TYPES), 0.0),
    number(
        "cutoff",
        "Cutoff",
        Range::Skewed {
            min: 20.0,
            max: 20_000.0,
            factor: 0.23,
        },
        1000.0,
        Unit::Hz,
    ),
    percent("resonance", "Resonance", 10.0),
    percent("drive", "Drive", 0.0),
    percent("character", "Character", 50.0),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Effect,
    id: "fx.filter",
    name: "FX Filter",
    slots: 1,
    numbered: false,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::Effect(|| Box::<FxFilter>::default(), 9),
};

#[derive(Default)]
struct FxFilter {
    sides: [Filter; 2],
    sample_rate: f32,
}

impl Effect for FxFilter {
    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for side in &mut self.sides {
            side.prepare(sample_rate);
        }
    }

    fn reset(&mut self) {
        self.sides.iter_mut().for_each(Filter::reset);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, _cx: &FxCtx) {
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
        let drive = params.get(DRIVE) / 100.0;
        for (side, audio) in self.sides.iter_mut().zip([left, right]) {
            let len = audio.len().min(CHUNK);
            if drive > 0.0 {
                let gain = 1.0 + 15.0 * drive;
                let amount = (drive * 4.0).min(1.0);
                for sample in audio.iter_mut() {
                    *sample += (soft_clip(*sample * gain) - *sample) * amount;
                }
            }
            side.process(kind, &mut audio[..len], from, to);
        }
    }

    fn tail_seconds(&self, _params: ParamBlock) -> f32 {
        0.3
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fx::testing::*;

    #[test]
    fn a_low_pass_removes_the_highs() {
        let level = |hz: f32| {
            let [l, _] = run(&DESC, &[("type", 1.0)], &sine(hz, 0.5, 9600));
            rms(&l[4800..])
        };
        assert!(level(100.0) > 0.3);
        assert!(level(10_000.0) < 0.01);
    }
}
