//! The metronome's sound, made on the exact sample of each beat. Safe on the audio thread.

use std::f32::consts::TAU;

const LOUDNESS: f32 = 0.3;
/// Hz, for the first beat of a bar and for the others.
const HIGH: f32 = 1600.0;
const LOW: f32 = 1070.0;
/// How long it takes to fall to a third.
const FALL_SECONDS: f32 = 0.012;
/// Quieter than this it has ended.
const SILENT: f32 = 0.0001;

pub struct Click {
    rate: f32,
    level: f32,
    fall: f32,
    /// In turns.
    phase: f32,
    step: f32,
}

impl Click {
    pub fn new(rate: f32) -> Self {
        Self {
            rate,
            level: 0.0,
            fall: (-1.0 / (FALL_SECONDS * rate)).exp(),
            phase: 0.0,
            step: 0.0,
        }
    }

    fn start(&mut self, first: bool) {
        self.level = LOUDNESS;
        // From zero, so that it does not click more than it should.
        self.phase = 0.0;
        self.step = if first { HIGH } else { LOW } / self.rate;
    }

    fn ring(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            if self.level < SILENT {
                self.level = 0.0;
                return;
            }
            let out = (self.phase * TAU).sin() * self.level;
            *l += out;
            *r += out;
            self.level *= self.fall;
            self.phase = (self.phase + self.step).fract();
        }
    }

    /// Adds the beats that begin in this stretch, which starts at sample `from`. `sample` says
    /// where a beat begins, and `beat` is one at or before the first of them. Without `on` it only
    /// lets the last one ring.
    pub fn mix(
        &mut self,
        [left, right]: [&mut [f32]; 2],
        from: u64,
        mut beat: u64,
        bar: u64,
        on: bool,
        sample: impl Fn(u64) -> u64,
    ) {
        let frames = left.len().min(right.len());
        let mut done = 0;
        let end = if on { from + frames as u64 } else { 0 };
        while let at = sample(beat)
            && at < end
        {
            if at >= from {
                let to = (at - from) as usize;
                self.ring(&mut left[done..to], &mut right[done..to]);
                self.start(beat.is_multiple_of(bar.max(1)));
                done = to;
            }
            beat += 1;
        }
        self.ring(&mut left[done..frames], &mut right[done..frames]);
    }
}
