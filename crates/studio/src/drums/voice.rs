//! One hit of one of our sounds, and how its pad shapes it.

use std::f32::consts::TAU;

/// Seconds of rise at the start, so that beginning in the middle of a sound does not click.
const RISE: f32 = 0.0005;
/// Below this a sound that is dying away has ended.
const SILENT: f32 = 0.001;

/// What a pad does to its sound. Worked out when the kit is built.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Shape {
    /// Which of the sounds.
    pub sound: usize,
    /// Semitones.
    pub tune: i32,
    /// How far into it a hit begins, 0 to below 1.
    pub start: f32,
    /// What is left of it after each sample. 1 leaves it as it is.
    pub fall: f32,
    /// How far the low-pass filter goes each sample. 1 is no filter.
    pub cut: f32,
    /// 0 to 1.
    pub drive: f32,
}

impl Shape {
    /// `decay` is seconds to fall by 60 dB, and `tone` the filter's Hz. Each at its most is none.
    pub fn new(
        rate: f32,
        sound: usize,
        tune: i8,
        start: f32,
        decay: f32,
        tone: f32,
        drive: f32,
    ) -> Self {
        let fall = if decay >= tern_song::LONGEST_DECAY {
            1.0
        } else {
            0.001f32.powf(1.0 / (decay * rate))
        };
        let cut = if tone >= tern_song::BRIGHTEST {
            1.0
        } else {
            1.0 - (-TAU * tone / rate).exp()
        };
        Self {
            sound,
            tune: tune.into(),
            start,
            fall,
            cut,
            drive,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Voice {
    /// The pad it belongs to.
    pub pad: usize,
    sound: usize,
    /// Where it is in its sound, and how far it goes each sample.
    at: f64,
    step: f64,
    level: f32,
    /// What is left of it, by its pad's decay.
    env: f32,
    low: f32,
    rise: f32,
    rise_step: f32,
    /// What is left of it after being cut off, and what each sample takes away.
    fade: f32,
    fade_step: f32,
    fall: f32,
    cut: f32,
    drive: f32,
}

impl Voice {
    /// `data` is the sound that `shape` names.
    pub fn new(
        pad: usize,
        shape: Shape,
        data: &[f32],
        rate: f32,
        velocity: f32,
        pitch: i32,
    ) -> Self {
        let semitones = shape.tune.saturating_add(pitch);
        let last = data.len().saturating_sub(1);
        Self {
            pad,
            sound: shape.sound,
            at: (f64::from(shape.start) * last as f64).floor(),
            step: (f64::from(semitones) / 12.0).exp2(),
            // Quieter hits drop away more than in a straight line, as they feel.
            level: velocity * velocity * 0.75 + velocity * 0.25,
            env: 1.0,
            low: 0.0,
            rise: 0.0,
            rise_step: 1.0 / (RISE * rate).max(1.0),
            fade: 1.0,
            fade_step: 0.0,
            fall: shape.fall,
            cut: shape.cut,
            drive: shape.drive,
        }
    }

    pub fn sound(&self) -> usize {
        self.sound
    }

    /// How much is left of it after being cut off.
    pub fn fade(&self) -> f32 {
        self.fade
    }

    /// Cuts it off over this many samples, or sooner if it is already going.
    pub fn cut_off(&mut self, samples: f32) {
        self.fade_step = self.fade_step.max(self.fade / samples.max(1.0));
    }

    /// Adds it to `out`. False once it has ended.
    pub fn render(&mut self, data: &[f32], out: &mut [f32]) -> bool {
        let driven = 1.0 + self.drive * 8.0;
        let full = (1.0 + self.drive * 8.0 * 0.6).tanh();
        for to in out {
            let at = self.at as usize;
            let Some(&here) = data.get(at) else {
                return false;
            };
            if self.env < SILENT || self.fade <= 0.0 {
                return false;
            }
            let next = data.get(at + 1).copied().unwrap_or(0.0);
            let part = (self.at - at as f64) as f32;
            let mut s = here + (next - here) * part;
            if self.drive > 0.0 {
                s = (s * driven).tanh() / full;
            }
            self.low += (s - self.low) * self.cut;
            self.rise = (self.rise + self.rise_step).min(1.0);
            *to += self.low * self.level * self.env * self.rise * self.fade;
            self.fade -= self.fade_step;
            self.env *= self.fall;
            self.at += self.step;
        }
        true
    }
}
