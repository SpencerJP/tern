//! One effect, with what every effect needs done around it in the same way: on and off without a
//! click, dry/wet mix, and getting over broken values. The synth's rack is made of these, and so is
//! any other chain of effects.

use crate::{
    module::{CHUNK, Effect, FX_MIX, FX_ON, FxCtx, ParamBlock},
    registry::{Factory, ModuleDesc, module},
};

pub struct FxUnit {
    desc: &'static ModuleDesc,
    effect: Box<dyn Effect>,
    /// Has sound inside it that must be cleared before it is used again.
    used: bool,
}

impl FxUnit {
    /// What there is to know of an effect, by a name such as `distortion`.
    pub fn describe(name: &str) -> Option<&'static ModuleDesc> {
        module(&format!("fx.{name}")).filter(|m| matches!(m.factory, Factory::Effect(..)))
    }

    /// None if the module is no effect. Call `prepare` before use.
    pub fn new(desc: &'static ModuleDesc) -> Option<Self> {
        let Factory::Effect(make, _) = desc.factory else {
            return None;
        };
        Some(Self {
            desc,
            effect: make(),
            used: false,
        })
    }

    pub fn desc(&self) -> &'static ModuleDesc {
        self.desc
    }

    /// Allocates.
    pub fn prepare(&mut self, sample_rate: f32) {
        self.effect.prepare(sample_rate);
    }

    pub fn reset(&mut self) {
        self.effect.reset();
        self.used = false;
    }

    /// How long it may ring after its input stops, with these values of its parameters.
    pub fn tail_seconds(&self, values: &[f32]) -> f32 {
        let on = values.get(FX_ON).is_some_and(|on| *on >= 0.5);
        if !on || values.len() < self.desc.params.len() {
            return 0.0;
        }
        self.effect.tail_seconds(ParamBlock {
            start: values,
            end: values,
        })
    }

    /// Works in place on at most `CHUNK` samples. `start` and `end` are the values of its parameters
    /// at either end of them, in the order of its description. Without all of those it does nothing.
    pub fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        [start, end]: [&[f32]; 2],
        cx: &FxCtx,
    ) {
        let len = left.len().min(right.len()).min(CHUNK);
        let (left, right) = (&mut left[..len], &mut right[..len]);
        if start.len().min(end.len()) < self.desc.params.len() {
            return;
        }
        if start[FX_ON] == 0.0 && end[FX_ON] == 0.0 {
            if std::mem::take(&mut self.used) {
                self.effect.reset();
            }
            return;
        }
        self.used = true;
        let (mut dry_left, mut dry_right) = ([0.0; CHUNK], [0.0; CHUNK]);
        dry_left[..len].copy_from_slice(left);
        dry_right[..len].copy_from_slice(right);
        self.effect
            .process(left, right, ParamBlock { start, end }, cx);
        // A broken effect must not take the rest of the sound with it.
        if !left.iter().chain(right.iter()).all(|s| s.is_finite()) {
            self.effect.reset();
            left.copy_from_slice(&dry_left[..len]);
            right.copy_from_slice(&dry_right[..len]);
            return;
        }
        let wet = |v: &[f32]| v[FX_ON] * v[FX_MIX] / 100.0;
        let (from, to) = (wet(start), wet(end));
        for (out, dry) in [(&mut *left, &dry_left), (&mut *right, &dry_right)] {
            for (i, sample) in out.iter_mut().enumerate() {
                let amount = from + (to - from) * (i + 1) as f32 / len as f32;
                *sample = dry[i] + (*sample - dry[i]) * amount;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_found_by_its_name_and_only_if_it_is_an_effect() {
        let desc = FxUnit::describe("compressor").unwrap();
        assert!(FxUnit::new(desc).is_some());
        assert!(FxUnit::describe("shiny").is_none());
        assert!(FxUnit::new(module("filter").unwrap()).is_none());
    }

    #[test]
    fn with_too_few_values_it_does_nothing() {
        let mut unit = FxUnit::new(FxUnit::describe("distortion").unwrap()).unwrap();
        unit.prepare(48_000.0);
        let cx = FxCtx {
            sample_rate: 48_000.0,
            tempo: 120.0,
        };
        let (mut left, mut right) = ([0.5; 8], [0.5; 8]);
        unit.process(&mut left, &mut right, [&[1.0, 100.0], &[1.0, 100.0]], &cx);
        assert_eq!(left, [0.5; 8]);
        assert_eq!(unit.tail_seconds(&[]), 0.0);
    }
}
