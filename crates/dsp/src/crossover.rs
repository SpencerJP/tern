//! Splits a sound into low, middle and high bands that add back up to the same level at every
//! frequency (Linkwitz-Riley, 24 dB per octave).

use std::f32::consts::{PI, SQRT_2};

/// One split point.
#[derive(Debug, Clone, Copy, Default)]
struct Split {
    a1: f32,
    a2: f32,
    a3: f32,
}

impl Split {
    /// `frequency` is in cycles per sample.
    fn new(frequency: f32) -> Self {
        let g = (PI * frequency.clamp(0.0001, 0.45)).tan();
        let a1 = 1.0 / (1.0 + g * (g + SQRT_2));
        let a2 = g * a1;
        Self { a1, a2, a3: g * a2 }
    }
}

/// A second-order Butterworth stage, giving both sides of the split (Andrew Simper's formulas).
#[derive(Debug, Clone, Copy, Default)]
struct Stage {
    state: [f32; 2],
}

impl Stage {
    #[inline]
    fn step(&mut self, c: &Split, input: f32) -> (f32, f32) {
        let [first, second] = &mut self.state;
        let v3 = input - *second;
        let v1 = c.a1 * *first + c.a2 * v3;
        let v2 = *second + c.a2 * *first + c.a3 * v3;
        *first = 2.0 * v1 - *first;
        *second = 2.0 * v2 - *second;
        (v2, input - SQRT_2 * v1 - v2)
    }
}

/// Two Butterworth stages in a row on each side.
#[derive(Debug, Clone, Copy, Default)]
struct Pair {
    first: Stage,
    low: Stage,
    high: Stage,
}

impl Pair {
    #[inline]
    fn step(&mut self, c: &Split, input: f32) -> (f32, f32) {
        let (low, high) = self.first.step(c, input);
        (self.low.step(c, low).0, self.high.step(c, high).1)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CrossoverCoefficients {
    lower: Split,
    upper: Split,
}

impl CrossoverCoefficients {
    /// Both frequencies are in cycles per sample.
    pub fn new(lower: f32, upper: f32) -> Self {
        Self {
            lower: Split::new(lower),
            upper: Split::new(upper),
        }
    }
}

/// One channel's split.
#[derive(Debug, Clone, Copy, Default)]
pub struct Crossover {
    lower: Pair,
    upper: Pair,
    /// Turns the low band's phase the way the upper split turns the other two.
    matching: Pair,
}

impl Crossover {
    /// The low, middle and high parts of one sample.
    #[inline]
    pub fn step(&mut self, c: &CrossoverCoefficients, input: f32) -> [f32; 3] {
        let (low, rest) = self.lower.step(&c.lower, input);
        let (mid, high) = self.upper.step(&c.upper, rest);
        let (a, b) = self.matching.step(&c.upper, low);
        [a + b, mid, high]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn the_bands_add_back_up_and_each_keeps_to_its_own_part() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let c = CrossoverCoefficients::new(90.0 / rate, 2_500.0 / rate);
            for (hz, home) in [
                (30.0, 0),
                (90.0, 9),
                (600.0, 1),
                (2_500.0, 9),
                (10_000.0, 2),
            ] {
                let mut split = Crossover::default();
                let len = rate as usize;
                let mut sum = Vec::with_capacity(len);
                let mut bands = [const { Vec::new() }; 3];
                for i in 0..len {
                    let x = (std::f32::consts::TAU * hz * i as f32 / rate).sin();
                    let out = split.step(&c, x);
                    sum.push(out.iter().sum());
                    for (band, v) in bands.iter_mut().zip(out) {
                        band.push(v);
                    }
                }
                let whole = rms(&sum[len / 2..]);
                assert!(
                    (whole - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01,
                    "{hz} Hz at {rate}: {whole}"
                );
                if home < 3 {
                    let own = rms(&bands[home][len / 2..]);
                    assert!(own > 0.65, "{hz} Hz at {rate}: {own}");
                }
            }
        }
    }
}
