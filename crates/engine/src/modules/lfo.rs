//! Low-frequency oscillators, used only as modulation sources.

use std::f32::consts::TAU;

use crate::{
    module::{ModSource, ParamBlock, Playhead, SourceCtx, number, percent, stepped},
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
const SMOOTH: usize = 6;

/// The smoothing knob against the low-pass time constant in seconds it gives, as measured in
/// Serum, so that its presets need no translation.
const SMOOTHING: [(f32, f32); 8] = [
    (0.0, 0.0),
    (25.0, 0.0006),
    (50.0, 0.0021),
    (62.5, 0.0047),
    (75.0, 0.0105),
    (87.5, 0.037),
    (95.0, 0.166),
    (100.0, 0.479),
];

/// Only add at the end.
pub const DIVISIONS: &[&str] = &[
    "4 bars", "2 bars", "1 bar", "1/2", "1/4", "1/8", "1/16", "1/32", "1/4 T", "1/8 T", "1/4 D",
    "1/8 D", "8 bars",
];
/// The length of each division in quarter notes.
const BEATS: [f32; 13] = [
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
    32.0,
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
    percent("smooth", "Smooth", 0.0),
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
    /// The output, which lags behind the shape when smoothing.
    held: f32,
    /// Where in its shape it last was, 0 to 1. Only for showing.
    phase: f32,
}

/// Cycles per second.
fn speed(params: &ParamBlock, tempo: f32) -> f32 {
    if params.get(SYNC) < 0.5 {
        return params.get(RATE);
    }
    let tempo = if tempo > 0.0 { tempo } else { 120.0 };
    tempo / 60.0 / beats(params)
}

/// The length of a synced cycle, in quarter notes.
fn beats(params: &ParamBlock) -> f32 {
    let beats = BEATS.get(params.get(DIVISION) as usize).copied();
    beats.unwrap_or(1.0)
}

fn time_constant(knob: f32) -> f32 {
    let knob = knob.clamp(0.0, 100.0);
    let above = SMOOTHING.iter().position(|(at, _)| *at >= knob);
    let above = above.unwrap_or(SMOOTHING.len() - 1).max(1);
    let ((from, low), (to, high)) = (SMOOTHING[above - 1], SMOOTHING[above]);
    let t = (knob - from) / (to - from);
    // The times grow by ratios, except from the first, which is nothing.
    if low > 0.0 {
        low * (high / low).powf(t)
    } else {
        high * t
    }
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
            // Smoothing rises from nothing on each new note.
            self.held = 0.0;
            // A free LFO is wherever it would be had it run since the song began, or since
            // playback did if there is no song.
            let ran = match cx.position {
                Some(at) if params.get(SYNC) >= 0.5 => at.beats / f64::from(beats(&params)),
                Some(at) => at.seconds * speed,
                None => cx.clock as f64 * speed / rate,
            };
            self.cycles = if mode == 1 { ran.rem_euclid(1.0) } else { 0.0 };
        }
        self.cycles += out.len() as f64 * speed / rate;
        let offset = f64::from(params.get(PHASE) / 100.0);
        let phase = if mode == 2 {
            (self.cycles + offset).min(1.0)
        } else {
            (self.cycles + offset).fract()
        } as f32;
        self.phase = phase;
        let shape = params.get(SHAPE) as usize;
        let now = match cx.shape {
            Some(drawn) if shape == SHAPES.len() - 1 => drawn.sample(phase),
            _ => value(shape, phase),
        };
        let seconds = time_constant(params.get(SMOOTH));
        self.held = if seconds > 0.0 {
            let elapsed = out.len() as f32 / self.sample_rate.max(1.0);
            self.held + (now - self.held) * (1.0 - (-elapsed / seconds).exp())
        } else {
            now
        };
        out.fill(self.held);
    }

    fn is_finished(&self) -> bool {
        true
    }

    fn playhead(&self) -> Option<Playhead> {
        self.started.then_some(Playhead {
            stage: 0,
            progress: self.phase,
            level: self.held,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_division_is_eight_bars() {
        let mut values = [0.0; PARAMS.len()];
        values[SYNC] = 1.0;
        values[DIVISION] = DIVISIONS.iter().position(|d| *d == "8 bars").unwrap() as f32;
        let params = ParamBlock {
            start: &values,
            end: &values,
        };
        // Thirty-two beats at 120 a minute take sixteen seconds.
        assert_eq!(speed(&params, 120.0), 1.0 / 16.0);
    }
}
