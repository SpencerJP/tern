//! A noise sample player. It can follow the keyboard, and can play once instead of looping.

use std::sync::OnceLock;

use tern_dsp::{Random, note_to_hz};

use crate::{
    module::{BlockCtx, Oscillator, ParamBlock, route_param, shared_params, stepped},
    params::{ParamDesc, Range},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const PHASE_PARAM: usize = 5;
const TRACK: usize = 6;
const ONE_SHOT: usize = 7;

/// New colours may only be added at the end.
const TYPES: &[&str] = &["White", "Pink", "Brown", "Crackle"];
/// Samples in each noise, recorded at `RATE`.
const LENGTH: usize = 1 << 16;
const RATE: f32 = 48_000.0;
/// The note at which a tracking noise plays at its recorded speed.
const ROOT: f32 = 60.0;

// A fully random start by default, or voices playing together would add up as one.
const SHARED: [ParamDesc; 5] = shared_params(100.0);

const PARAMS: &[ParamDesc] = &[
    SHARED[0],
    SHARED[1],
    SHARED[2],
    SHARED[3],
    SHARED[4],
    stepped("type", "Type", Range::Choice(TYPES), 0.0),
    stepped("track", "Key Track", Range::Bool, 0.0),
    stepped("oneshot", "One Shot", Range::Bool, 0.0),
    route_param(),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Osc,
    id: "noise",
    name: "Noise",
    slots: 1,
    numbered: false,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::Osc(|| Box::<Noise>::default()),
};

/// Built once, then never changed. The engine makes the first call before processing audio.
pub fn samples() -> &'static [Vec<f32>] {
    static SAMPLES: OnceLock<Vec<Vec<f32>>> = OnceLock::new();
    SAMPLES.get_or_init(|| {
        let mut random = Random::new(1);
        let white: Vec<f32> = (0..LENGTH)
            .map(|_| random.next_value() * 2.0 - 1.0)
            .collect();
        // Sums of slower and slower smoothing give about -3 dB per octave.
        let mut slow = [0.0f32; 3];
        let pink = white
            .iter()
            .map(|w| {
                slow[0] = 0.99765 * slow[0] + w * 0.099046;
                slow[1] = 0.963 * slow[1] + w * 0.296_516_4;
                slow[2] = 0.57 * slow[2] + w * 1.052_691_3;
                (slow.iter().sum::<f32>() + w * 0.1848) * 0.2
            })
            .collect();
        let mut sum = 0.0;
        let brown = white
            .iter()
            .map(|w| {
                sum = 0.99 * sum + w * 0.1;
                sum
            })
            .collect();
        let crackle = white
            .iter()
            .map(|w| if w.abs() > 0.998 { w.signum() } else { 0.0 })
            .collect();
        vec![white, pink, brown, crackle]
    })
}

#[derive(Default)]
struct Noise {
    /// In samples.
    at: f64,
    played: f64,
}

impl Oscillator for Noise {
    fn reset(&mut self, phase: f32, spread: f32, random: &mut Random) {
        let start = (phase + spread * random.next_value()).rem_euclid(1.0);
        self.at = f64::from(start) * LENGTH as f64;
        self.played = 0.0;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, cx: &BlockCtx) {
        left.fill(0.0);
        right.fill(0.0);
        let Some(sample) = samples().get(params.get(PHASE_PARAM) as usize) else {
            return;
        };
        let pitch = if params.get(TRACK) >= 0.5 {
            note_to_hz(cx.note) / note_to_hz(ROOT)
        } else {
            1.0
        };
        let step = f64::from(pitch * RATE / cx.sample_rate);
        let once = params.get(ONE_SHOT) >= 0.5;
        for (l, r) in left.iter_mut().zip(right) {
            if once && self.played >= LENGTH as f64 {
                break;
            }
            let index = self.at as usize % LENGTH;
            let t = self.at.fract() as f32;
            let (a, b) = (sample[index], sample[(index + 1) % LENGTH]);
            *l = a + (b - a) * t;
            *r = *l;
            self.at = (self.at + step) % LENGTH as f64;
            self.played += step;
        }
    }
}
