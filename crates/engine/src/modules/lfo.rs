//! Low-frequency oscillators, used only as modulation sources.

use std::f32::consts::TAU;

use crate::{
    module::{ModSource, ParamBlock, SourceCtx, number, percent, stepped},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

pub const SLOTS: usize = 8;

const RATE: usize = 0;
const SYNC: usize = 1;
const DIVISION: usize = 2;
const MODE: usize = 3;
const SHAPE: usize = 4;
const PHASE: usize = 5;

/// Only add at the end.
pub const DIVISIONS: &[&str] = &[
    "4 bars", "2 bars", "1 bar", "1/2", "1/4", "1/8", "1/16", "1/32", "1/4 T", "1/8 T", "1/4 D",
    "1/8 D",
];
/// The length of each division in quarter notes.
const BEATS: [f32; 12] = [
    16.0,
    8.0,
    4.0,
    2.0,
    1.0,
    0.5,
    0.25,
    0.125,
    2.0 / 3.0,
    1.0 / 3.0,
    1.5,
    0.75,
];
pub const MODES: &[&str] = &["Retrigger", "Free", "One Shot"];
pub const SHAPES: &[&str] = &["Triangle", "Sine", "Saw Up", "Saw Down", "Square", "Custom"];

const PARAMS: &[ParamDesc] = &[
    number(
        "rate",
        "Rate",
        Range::Skewed {
            min: 0.01,
            max: 50.0,
            factor: 0.3,
        },
        2.0,
        Unit::Hz,
    ),
    stepped("sync", "Sync", Range::Bool, 0.0),
    stepped("division", "Division", Range::Choice(DIVISIONS), 4.0),
    stepped("mode", "Mode", Range::Choice(MODES), 0.0),
    stepped("shape", "Shape", Range::Choice(SHAPES), 0.0),
    percent("phase", "Phase", 0.0),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::ModSource,
    id: "lfo",
    name: "LFO",
    slots: SLOTS,
    numbered: true,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::ModSource(|| Box::<Lfo>::default()),
};

#[derive(Default)]
struct Lfo {
    sample_rate: f32,
    /// Cycles since the start. `f64`, so a slow free LFO stays accurate for hours.
    cycles: f64,
    started: bool,
}

/// Cycles per second.
fn speed(params: &ParamBlock, tempo: f32) -> f32 {
    if params.get(SYNC) < 0.5 {
        return params.get(RATE);
    }
    let tempo = if tempo > 0.0 { tempo } else { 120.0 };
    let beats = BEATS.get(params.get(DIVISION) as usize).copied();
    tempo / 60.0 / beats.unwrap_or(1.0)
}

fn value(shape: usize, phase: f32) -> f32 {
    match shape {
        1 => 0.5 + 0.5 * (TAU * phase).sin(),
        2 => phase,
        3 => 1.0 - phase,
        4 => f32::from(u8::from(phase < 0.5)),
        _ => 1.0 - (2.0 * phase - 1.0).abs(),
    }
}

impl ModSource for Lfo {
    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
    }

    fn reset(&mut self) {
        self.cycles = 0.0;
        self.started = false;
    }

    fn note_on(&mut self) {
        self.started = false;
    }

    fn note_off(&mut self) {}

    fn process(&mut self, out: &mut [f32], params: ParamBlock, cx: &SourceCtx) {
        let mode = params.get(MODE) as usize;
        let speed = f64::from(speed(&params, cx.tempo));
        let rate = f64::from(self.sample_rate.max(1.0));
        if !self.started {
            self.started = true;
            // A free LFO is wherever it would be had it run since playback began.
            self.cycles = if mode == 1 {
                (cx.clock as f64 * speed / rate).fract()
            } else {
                0.0
            };
        }
        self.cycles += out.len() as f64 * speed / rate;
        let offset = f64::from(params.get(PHASE) / 100.0);
        let phase = if mode == 2 {
            (self.cycles + offset).min(1.0)
        } else {
            (self.cycles + offset).fract()
        } as f32;
        let shape = params.get(SHAPE) as usize;
        let now = match cx.shape {
            Some(drawn) if shape == SHAPES.len() - 1 => drawn.sample(phase),
            _ => value(shape, phase),
        };
        out.fill(now);
    }

    fn is_finished(&self) -> bool {
        true
    }
}
