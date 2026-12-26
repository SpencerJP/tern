//! Delay, attack, hold, decay, sustain, release. Envelope 1 sets each voice's volume.

use crate::{
    module::{ModSource, ParamBlock, Playhead, SourceCtx},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

pub const SLOTS: usize = 4;

const DELAY: usize = 0;
const ATTACK: usize = 1;
const HOLD: usize = 2;
const DECAY: usize = 3;
const SUSTAIN: usize = 4;
const RELEASE: usize = 5;
const ATTACK_CURVE: usize = 6;
const DECAY_CURVE: usize = 7;
const RELEASE_CURVE: usize = 8;

const fn time(id: &'static str, name: &'static str, max: f32, default: f32) -> ParamDesc {
    ParamDesc {
        id,
        name,
        range: Range::Skewed {
            min: 0.0,
            max,
            factor: 0.25,
        },
        default,
        unit: Unit::Seconds,
        smoothing_ms: 0.0,
        modulatable: true,
    }
}

const fn curve(id: &'static str, name: &'static str) -> ParamDesc {
    ParamDesc {
        id,
        name,
        range: Range::Linear {
            min: -100.0,
            max: 100.0,
        },
        default: 0.0,
        unit: Unit::Percent,
        smoothing_ms: 0.0,
        modulatable: false,
    }
}

const PARAMS: &[ParamDesc] = &[
    time("delay", "Delay", 10.0, 0.0),
    time("attack", "Attack", 20.0, 0.002),
    time("hold", "Hold", 10.0, 0.0),
    time("decay", "Decay", 20.0, 0.5),
    ParamDesc {
        id: "sustain",
        name: "Sustain",
        range: Range::Linear {
            min: 0.0,
            max: 100.0,
        },
        default: 100.0,
        unit: Unit::Percent,
        smoothing_ms: 5.0,
        modulatable: true,
    },
    time("release", "Release", 20.0, 0.02),
    curve("attack_curve", "Attack Curve"),
    curve("decay_curve", "Decay Curve"),
    curve("release_curve", "Release Curve"),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::ModSource,
    id: "env",
    name: "Env",
    slots: SLOTS,
    numbered: true,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::ModSource(|| Box::<Envelope>::default()),
};

#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Stage {
    #[default]
    Idle,
    Delay,
    Attack,
    Hold,
    Decay,
    Sustain,
    Release,
}

#[derive(Default)]
struct Envelope {
    sample_rate: f32,
    stage: Stage,
    /// Samples spent in this stage.
    elapsed: u32,
    /// How far through a timed stage, 0 to 1. Only for showing.
    through: f32,
    level: f32,
    /// The level the current stage started from.
    from: f32,
}

/// Bends 0..1 progress. Positive values start slowly, negative ones quickly.
fn bend(t: f32, percent: f32) -> f32 {
    let k = percent * 0.06;
    if k.abs() < 0.01 {
        t
    } else {
        (k * t).exp_m1() / k.exp_m1()
    }
}

impl Envelope {
    fn enter(&mut self, stage: Stage) {
        self.stage = stage;
        self.elapsed = 0;
        self.through = 0.0;
        self.from = self.level;
    }

    /// Progress through a stage of `seconds`, or `None` once it is over.
    fn progress(&mut self, seconds: f32) -> Option<f32> {
        let length = (seconds * self.sample_rate).round() as u32;
        (self.elapsed < length).then(|| {
            self.elapsed += 1;
            self.through = self.elapsed as f32 / length as f32;
            self.through
        })
    }

    /// One sample. A stage lasting no time is passed through within the same sample.
    fn step(&mut self, p: &ParamBlock, sustain: f32) -> f32 {
        loop {
            match self.stage {
                Stage::Idle => return 0.0,
                Stage::Delay => match self.progress(p.get(DELAY)) {
                    Some(_) => return self.level,
                    None => self.enter(Stage::Attack),
                },
                Stage::Attack => match self.progress(p.get(ATTACK)) {
                    Some(t) => {
                        self.level = self.from + (1.0 - self.from) * bend(t, p.get(ATTACK_CURVE));
                        return self.level;
                    }
                    None => {
                        self.level = 1.0;
                        self.enter(Stage::Hold);
                    }
                },
                Stage::Hold => match self.progress(p.get(HOLD)) {
                    Some(_) => return self.level,
                    None => self.enter(Stage::Decay),
                },
                Stage::Decay => match self.progress(p.get(DECAY)) {
                    Some(t) => {
                        let shaped = bend(t, p.get(DECAY_CURVE));
                        self.level = self.from + (sustain - self.from) * shaped;
                        return self.level;
                    }
                    None => self.enter(Stage::Sustain),
                },
                Stage::Sustain => {
                    self.level = sustain;
                    return self.level;
                }
                Stage::Release => match self.progress(p.get(RELEASE)) {
                    Some(t) => {
                        self.level = self.from * (1.0 - bend(t, p.get(RELEASE_CURVE)));
                        return self.level;
                    }
                    None => {
                        self.level = 0.0;
                        self.enter(Stage::Idle);
                    }
                },
            }
        }
    }
}

impl ModSource for Envelope {
    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
    }

    fn reset(&mut self) {
        self.level = 0.0;
        self.enter(Stage::Idle);
    }

    fn note_on(&mut self) {
        self.enter(Stage::Delay);
    }

    fn note_off(&mut self) {
        if self.stage != Stage::Idle {
            self.enter(Stage::Release);
        }
    }

    fn process(&mut self, out: &mut [f32], params: ParamBlock, _cx: &SourceCtx) {
        let (from, to) = params.ramp(SUSTAIN);
        let step = (to - from) / out.len().max(1) as f32;
        let mut sustain = from;
        for value in out {
            sustain += step;
            *value = self.step(&params, sustain / 100.0);
        }
    }

    fn is_finished(&self) -> bool {
        self.stage == Stage::Idle
    }

    /// The stages are numbered from delay, 0, to release, 5.
    fn playhead(&self) -> Option<Playhead> {
        let stage = match self.stage {
            Stage::Idle => return None,
            Stage::Delay => 0,
            Stage::Attack => 1,
            Stage::Hold => 2,
            Stage::Decay => 3,
            Stage::Sustain => 4,
            Stage::Release => 5,
        };
        Some(Playhead {
            stage,
            progress: self.through,
            level: self.level,
        })
    }
}
