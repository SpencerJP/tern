//! Echoes, in seconds or in time with the song, optionally bouncing from side to side.

use tern_dsp::DelayLine;

use crate::{
    module::{Effect, FxCtx, ParamBlock, fx_mix, fx_on, number, percent, stepped},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

const SYNC: usize = 2;
const TIME: usize = 3;
const DIVISION: usize = 4;
const FEEDBACK: usize = 5;
const TONE: usize = 6;
const PING_PONG: usize = 7;
const SPLIT: usize = 8;
const TIME_R: usize = 9;
const DIVISION_R: usize = 10;

const LONGEST_SECONDS: f32 = 4.0;
/// Time constant for sliding to a new time, which bends the pitch like tape instead of clicking.
const SLIDE_SECONDS: f32 = 0.08;

/// Only add at the end.
pub const DIVISIONS: &[&str] = &[
    "1/2", "1/4", "1/8", "1/16", "1/32", "1/4 T", "1/8 T", "1/16 T", "1/4 D", "1/8 D", "1/16 D",
    "1 bar",
];
/// The length of each in quarter notes.
const BEATS: [f32; 12] = [
    2.0,
    1.0,
    0.5,
    0.25,
    0.125,
    2.0 / 3.0,
    1.0 / 3.0,
    1.0 / 6.0,
    1.5,
    0.75,
    0.375,
    4.0,
];

const fn time(id: &'static str, name: &'static str) -> ParamDesc {
    let range = Range::Skewed {
        min: 0.001,
        max: 2.0,
        factor: 0.4,
    };
    number(id, name, range, 0.3, Unit::Seconds)
}

const PARAMS: &[ParamDesc] = &[
    fx_on(),
    fx_mix(30.0),
    stepped("sync", "Sync", Range::Bool, 1.0),
    time("time", "Time"),
    stepped("division", "Division", Range::Choice(DIVISIONS), 9.0),
    percent("feedback", "Feedback", 40.0),
    number(
        "tone",
        "Tone",
        Range::Skewed {
            min: 200.0,
            max: 20_000.0,
            factor: 0.3,
        },
        6_000.0,
        Unit::Hz,
    ),
    stepped("pingpong", "Ping Pong", Range::Bool, 0.0),
    // Off: the right side follows the left.
    stepped("split", "Split", Range::Bool, 0.0),
    time("time_r", "Time R"),
    stepped("division_r", "Division R", Range::Choice(DIVISIONS), 9.0),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Effect,
    id: "fx.delay",
    name: "Delay",
    slots: 1,
    numbered: false,
    params: PARAMS,
    first_slot_defaults: &[],
    factory: Factory::Effect(|| Box::<Delay>::default(), 5),
};

#[derive(Default)]
struct Delay {
    lines: [DelayLine; 2],
    damped: [f32; 2],
    /// The delay now in use on each side, in samples. 0 until the first block.
    samples: [f32; 2],
    sample_rate: f32,
    tempo: f32,
}

/// The delay on the left and the right.
fn seconds(params: &ParamBlock, tempo: f32) -> [f32; 2] {
    let tempo = if tempo > 0.0 { tempo } else { 120.0 };
    let side = |time: usize, division: usize| {
        if params.get(SYNC) < 0.5 {
            return params.get(time);
        }
        let beats = BEATS.get(params.get(division) as usize).copied();
        (beats.unwrap_or(1.0) * 60.0 / tempo).min(LONGEST_SECONDS)
    };
    let left = side(TIME, DIVISION);
    if params.get(SPLIT) < 0.5 {
        [left, left]
    } else {
        [left, side(TIME_R, DIVISION_R)]
    }
}

impl Effect for Delay {
    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for line in &mut self.lines {
            line.resize((LONGEST_SECONDS * sample_rate) as usize);
        }
        self.reset();
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(DelayLine::clear);
        self.damped = [0.0; 2];
        self.samples = [0.0; 2];
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, cx: &FxCtx) {
        self.tempo = cx.tempo;
        let rate = self.sample_rate;
        let target = seconds(&params, cx.tempo).map(|s| (s * rate).max(1.0));
        if self.samples[0] == 0.0 {
            self.samples = target;
        }
        let slide = 1.0 - (-1.0 / (SLIDE_SECONDS * rate)).exp();
        let tone = (1.0 - (-std::f32::consts::TAU * params.get(TONE) / rate).exp()).min(1.0);
        let feedback = params.ramp(FEEDBACK);
        let bounce = params.get(PING_PONG) >= 0.5;
        let len = left.len().min(right.len());
        for i in 0..len {
            let t = (i + 1) as f32 / len as f32;
            let feedback = (feedback.0 + (feedback.1 - feedback.0) * t) / 100.0 * 0.95;
            let mut echo = [0.0; 2];
            for (side, out) in echo.iter_mut().enumerate() {
                self.samples[side] += slide * (target[side] - self.samples[side]);
                *out = self.lines[side].read(self.samples[side]);
                self.damped[side] += tone * (*out - self.damped[side]);
            }
            let feeds = if bounce {
                // Everything goes in on the left, then crosses over with each echo.
                [
                    0.5 * (left[i] + right[i]) + self.damped[1] * feedback,
                    self.damped[0] * feedback,
                ]
            } else {
                [
                    left[i] + self.damped[0] * feedback,
                    right[i] + self.damped[1] * feedback,
                ]
            };
            for (line, feed) in self.lines.iter_mut().zip(feeds) {
                line.push(feed);
            }
            (left[i], right[i]) = (echo[0], echo[1]);
        }
    }

    fn tail_seconds(&self, params: ParamBlock) -> f32 {
        let feedback = params.get(FEEDBACK) / 100.0 * 0.95;
        // Echoes until they are 60 dB down.
        let echoes = if feedback > 0.001 {
            (-6.9 / feedback.ln()).ceil()
        } else {
            0.0
        };
        let [left, right] = seconds(&params, self.tempo);
        (left.max(right) * (echoes + 1.0)).min(20.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fx::testing::*;

    #[test]
    fn echoes_arrive_on_time_and_get_quieter() {
        let settings = [("sync", 0.0), ("time", 0.1), ("feedback", 50.0)];
        let [l, _] = run(&DESC, &settings, &impulse(15_000));
        assert!((l[4800] - 1.0).abs() < 0.01, "{}", l[4800]);
        assert!(rms(&l[..4790]) < 1e-6);
        let second = l[9500..9700].iter().fold(0.0f32, |p, s| p.max(s.abs()));
        assert!(second > 0.1 && second < 0.5, "{second}");
    }

    #[test]
    fn synced_time_follows_the_tempo_and_ping_pong_crosses_over() {
        // 1/8 at 120 beats a minute is a quarter of a second.
        let settings = [("division", 2.0), ("pingpong", 1.0)];
        let [l, r] = run(&DESC, &settings, &impulse(30_000));
        assert!(l[12_000].abs() > 0.9);
        assert!(rms(&r[..23_000]) < 1e-6);
        assert!(rms(&r[23_900..24_200]) > 0.001);
    }

    #[test]
    fn the_right_side_has_its_own_time_when_split() {
        let free = [("sync", 0.0), ("time", 0.1), ("time_r", 0.15)];
        let [_, r] = run(&DESC, &free, &impulse(15_000));
        assert!(r[4800].abs() > 0.9, "without split both sides use the left time");

        let split: Vec<_> = free.iter().copied().chain([("split", 1.0)]).collect();
        let [l, r] = run(&DESC, &split, &impulse(15_000));
        assert!(l[4800].abs() > 0.9);
        assert!(rms(&r[..7190]) < 1e-6);
        assert!(r[7200].abs() > 0.9);

        // 1/8 on the left and 1/16 on the right, at 120 beats a minute.
        let synced = [("split", 1.0), ("division", 2.0), ("division_r", 3.0)];
        let [l, r] = run(&DESC, &synced, &impulse(15_000));
        assert!(l[12_000].abs() > 0.9 && r[6_000].abs() > 0.9);
    }
}
