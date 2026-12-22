//! Doubling and halving the sample rate with a minimum-phase half-band filter: two chains of
//! allpasses, so it adds no latency to speak of. The coefficients are the standard elliptic
//! design, worked out here rather than copied.

use std::f64::consts::{FRAC_PI_4, PI};

/// Allpasses in the two chains together.
const COEFFICIENTS: usize = 8;

/// `transition` is the width of the filter's slope, as a part of the higher sample rate.
fn design(transition: f64) -> [f32; COEFFICIENTS] {
    let k = ((1.0 - transition * 2.0) * FRAC_PI_4).tan().powi(2);
    let root = (1.0 - k * k).powf(0.25);
    let e = 0.5 * (1.0 - root) / (1.0 + root);
    let e4 = e.powi(4);
    let q = e * (1.0 + e4 * (2.0 + e4 * (15.0 + 150.0 * e4)));
    let order = (COEFFICIENTS * 2 + 1) as f64;
    std::array::from_fn(|index| {
        let c = (index + 1) as f64;
        let (mut top, mut bottom) = (0.0, 0.0);
        // Both series shrink so fast that a handful of terms is exact.
        for i in 0..12i32 {
            let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
            let i = f64::from(i);
            top += sign * q.powf(i * (i + 1.0)) * ((2.0 * i + 1.0) * c * PI / order).sin();
            if i > 0.0 {
                bottom += sign * q.powf(i * i) * (2.0 * i * c * PI / order).cos();
            }
        }
        let ww = (top * q.powf(0.25) / (bottom + 0.5)).powi(2);
        let x = ((1.0 - ww * k) * (1.0 - ww / k)).sqrt() / (1.0 + ww);
        ((1.0 - x) / (1.0 + x)) as f32
    })
}

#[derive(Debug, Clone, Copy, Default)]
struct Allpass {
    a: f32,
    x: f32,
    y: f32,
}

impl Allpass {
    #[inline]
    fn step(&mut self, input: f32) -> f32 {
        let out = self.a * (input - self.y) + self.x;
        self.x = input;
        self.y = out;
        out
    }
}

/// One direction of rate change. Use one for going up and another for coming down.
#[derive(Debug, Clone, Copy)]
pub struct HalfBand {
    paths: [[Allpass; COEFFICIENTS / 2]; 2],
}

impl Default for HalfBand {
    fn default() -> Self {
        let coefficients = design(0.05);
        let paths = std::array::from_fn(|path| {
            std::array::from_fn(|stage| Allpass {
                a: coefficients[stage * 2 + path],
                ..Allpass::default()
            })
        });
        Self { paths }
    }
}

impl HalfBand {
    pub fn reset(&mut self) {
        for stage in self.paths.iter_mut().flatten() {
            (stage.x, stage.y) = (0.0, 0.0);
        }
    }

    #[inline]
    fn run(&mut self, path: usize, input: f32) -> f32 {
        self.paths[path].iter_mut().fold(input, |v, s| s.step(v))
    }

    /// One sample in, two out at twice the rate.
    #[inline]
    pub fn up(&mut self, input: f32) -> [f32; 2] {
        [self.run(0, input), self.run(1, input)]
    }

    /// Two samples in, one out at half the rate.
    #[inline]
    pub fn down(&mut self, [first, second]: [f32; 2]) -> f32 {
        0.5 * (self.run(0, second) + self.run(1, first))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud a sine at `frequency` (of the higher rate) comes out of the downsampler.
    fn through(frequency: f64) -> f64 {
        let mut filter = HalfBand::default();
        let wave = |n: usize| (2.0 * PI * frequency * n as f64).sin() as f32;
        let out: Vec<f32> = (0..4096)
            .map(|n| filter.down([wave(2 * n), wave(2 * n + 1)]))
            .collect();
        let power: f64 = out[2048..].iter().map(|s| f64::from(*s).powi(2)).sum();
        10.0 * (power / 1024.0).max(1e-20).log10()
    }

    #[test]
    fn keeps_the_lows_and_removes_what_would_fold_back() {
        for f in [0.01, 0.1, 0.2] {
            assert!(through(f).abs() < 0.1, "{f}: {}", through(f));
        }
        for f in [0.3, 0.35, 0.45] {
            assert!(through(f) < -80.0, "{f}: {}", through(f));
        }
    }
}
