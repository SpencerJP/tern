//! Pure DSP maths. No I/O, no allocation in processing code.

mod crossover;
mod delay;
mod denormals;
mod eq;
mod fft;
mod filter;
mod halfband;
mod random;
mod wavetable;
pub use crossover::{Crossover, CrossoverCoefficients};
pub use delay::DelayLine;
pub use denormals::FlushToZero;
pub use eq::{EqBand, EqCoefficients, EqKind};
pub use fft::{Fft, fft};
pub use filter::{Filter, FilterKind, FilterSettings, MorphCoefficients, MorphFilter, soft_clip};
pub use halfband::HalfBand;
pub use random::Random;
pub use wavetable::{FRAME, Harmonics, MAX_FRAMES, Reader, TableData, Wavetable};

/// MIDI note number to frequency in Hz (A4 = note 69 = 440 Hz).
pub fn note_to_hz(note: f32) -> f32 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

/// Decibels to linear gain.
pub fn db_to_gain(db: f32) -> f32 {
    (db * (std::f32::consts::LN_10 / 20.0)).exp()
}

/// Moves linearly to a target over a fixed time. Avoids zipper noise.
#[derive(Debug, Clone, Copy)]
pub struct LinearSmoother {
    current: f32,
    target: f32,
    step: f32,
    remaining: u32,
    ramp_samples: u32,
}

impl LinearSmoother {
    pub fn new(value: f32) -> Self {
        Self {
            current: value,
            target: value,
            step: 0.0,
            remaining: 0,
            ramp_samples: 1,
        }
    }

    pub fn prepare(&mut self, sample_rate: f32, ramp_ms: f32) {
        self.ramp_samples = ((sample_rate * ramp_ms / 1000.0) as u32).max(1);
        self.snap(self.target);
    }

    pub fn snap(&mut self, value: f32) {
        self.current = value;
        self.target = value;
        self.remaining = 0;
    }

    pub fn set_target(&mut self, target: f32) {
        if target != self.target {
            self.target = target;
            self.remaining = self.ramp_samples;
            self.step = (target - self.current) / self.ramp_samples as f32;
        }
    }

    /// Goes to `target` in this many samples, in place of its usual time. None is at once.
    pub fn glide(&mut self, target: f32, samples: u32) {
        if samples == 0 {
            return self.snap(target);
        }
        self.target = target;
        self.remaining = samples;
        self.step = (target - self.current) / samples as f32;
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn current(&self) -> f32 {
        self.current
    }

    /// The same as calling `next_value` `samples` times.
    pub fn advance(&mut self, samples: u32) -> f32 {
        let steps = samples.min(self.remaining);
        self.remaining -= steps;
        self.current = if self.remaining == 0 {
            self.target
        } else {
            self.current + self.step * steps as f32
        };
        self.current
    }

    pub fn next_value(&mut self) -> f32 {
        if self.remaining > 0 {
            self.remaining -= 1;
            self.current = if self.remaining == 0 {
                self.target
            } else {
                self.current + self.step
            };
        }
        self.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a4_is_440() {
        assert!((note_to_hz(69.0) - 440.0).abs() < 1e-3);
        assert!((note_to_hz(57.0) - 220.0).abs() < 1e-3);
    }

    #[test]
    fn a_glide_takes_the_time_it_is_given() {
        let mut s = LinearSmoother::new(0.0);
        s.prepare(1000.0, 100.0);
        s.glide(1.0, 32);
        assert_eq!(s.advance(16), 0.5);
        s.glide(2.0, 32);
        assert_eq!((s.advance(32), s.target()), (2.0, 2.0));
        s.glide(3.0, 0);
        assert_eq!(s.current(), 3.0);
        // The usual time is as it was.
        s.set_target(4.0);
        assert_eq!(s.advance(50), 3.5);
    }

    #[test]
    fn smoother_reaches_target_exactly() {
        let mut s = LinearSmoother::new(0.0);
        s.prepare(1000.0, 10.0);
        s.set_target(1.0);
        for _ in 0..10 {
            s.next_value();
        }
        assert_eq!(s.next_value(), 1.0);
    }
}
