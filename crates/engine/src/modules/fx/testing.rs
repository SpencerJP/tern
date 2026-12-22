//! Runs one effect on its own.

use crate::{
    module::{CHUNK, Effect, FxCtx, ParamBlock},
    registry::{Factory, ModuleDesc},
};

pub const RATE: f32 = 48_000.0;

/// The defaults, with the effect on, changed by `settings`.
pub fn values(desc: &ModuleDesc, settings: &[(&str, f32)]) -> Vec<f32> {
    let mut values: Vec<f32> = desc.params.iter().map(|p| p.default).collect();
    for (id, value) in [("on", 1.0)].iter().chain(settings) {
        let at = desc.params.iter().position(|p| p.id == *id);
        values[at.unwrap_or_else(|| panic!("{} has no {id}", desc.id))] = *value;
    }
    values
}

pub fn build(desc: &ModuleDesc, rate: f32) -> Box<dyn Effect> {
    let Factory::Effect(make, _) = desc.factory else {
        panic!("{} is not an effect", desc.id);
    };
    let mut effect = make();
    effect.prepare(rate);
    effect.reset();
    effect
}

/// Feeds `input` (the same on both sides) through in chunks, and returns the wet sound.
pub fn feed(effect: &mut dyn Effect, values: &[f32], rate: f32, input: &[f32]) -> [Vec<f32>; 2] {
    let (mut left, mut right) = (input.to_vec(), input.to_vec());
    let params = ParamBlock {
        start: values,
        end: values,
    };
    let cx = FxCtx {
        sample_rate: rate,
        tempo: 120.0,
    };
    for (l, r) in left.chunks_mut(CHUNK).zip(right.chunks_mut(CHUNK)) {
        effect.process(l, r, params, &cx);
    }
    [left, right]
}

pub fn run(desc: &ModuleDesc, settings: &[(&str, f32)], input: &[f32]) -> [Vec<f32>; 2] {
    let mut effect = build(desc, RATE);
    feed(effect.as_mut(), &values(desc, settings), RATE, input)
}

pub fn sine(hz: f32, amplitude: f32, len: usize) -> Vec<f32> {
    let step = std::f32::consts::TAU * hz / RATE;
    (0..len)
        .map(|i| amplitude * (step * i as f32).sin())
        .collect()
}

pub fn impulse(len: usize) -> Vec<f32> {
    let mut out = vec![0.0; len];
    out[0] = 1.0;
    out
}

pub fn rms(audio: &[f32]) -> f32 {
    (audio.iter().map(|s| s * s).sum::<f32>() / audio.len() as f32).sqrt()
}

/// How much of `hz` is in `audio`, as an amplitude.
pub fn at(audio: &[f32], hz: f32) -> f32 {
    let step = std::f64::consts::TAU * f64::from(hz) / f64::from(RATE);
    let (mut re, mut im) = (0.0, 0.0);
    for (i, s) in audio.iter().enumerate() {
        re += f64::from(*s) * (step * i as f64).cos();
        im += f64::from(*s) * (step * i as f64).sin();
    }
    (2.0 * re.hypot(im) / audio.len() as f64) as f32
}
