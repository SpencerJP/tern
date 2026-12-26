/// An in-place radix-2 FFT with its sines worked out beforehand, which is most of the work. Making
/// one allocates; running it does not.
pub struct Fft {
    /// The cosine and sine of each step of half a turn backwards.
    turns: Vec<(f64, f64)>,
}

impl Fft {
    /// For lengths up to `longest`, a power of two.
    pub fn new(longest: usize) -> Self {
        assert!(longest.is_power_of_two());
        let turn = -std::f64::consts::TAU / longest as f64;
        let turns = (0..longest / 2).map(|k| {
            let (sin, cos) = (turn * k as f64).sin_cos();
            (cos, sin)
        });
        Self {
            turns: turns.collect(),
        }
    }

    /// Both slices must have the same length, a power of two no longer than `longest`.
    pub fn run(&self, real: &mut [f64], imaginary: &mut [f64]) {
        let n = real.len();
        assert!(n.is_power_of_two() && imaginary.len() == n && n / 2 <= self.turns.len());
        let mut j = 0;
        for i in 1..n {
            let mut bit = n >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j |= bit;
            if i < j {
                real.swap(i, j);
                imaginary.swap(i, j);
            }
        }
        let mut half = 1;
        while half < n {
            let step = self.turns.len() / half;
            let pairs = real.chunks_exact_mut(half * 2);
            for (real, imaginary) in pairs.zip(imaginary.chunks_exact_mut(half * 2)) {
                let (real_a, real_b) = real.split_at_mut(half);
                let (imaginary_a, imaginary_b) = imaginary.split_at_mut(half);
                let a = real_a.iter_mut().zip(imaginary_a);
                let b = real_b.iter_mut().zip(imaginary_b);
                let turns = self.turns.iter().step_by(step);
                for (((real_a, imaginary_a), (real_b, imaginary_b)), (cos, sin)) in
                    a.zip(b).zip(turns)
                {
                    let re = *real_b * cos - *imaginary_b * sin;
                    let im = *real_b * sin + *imaginary_b * cos;
                    *real_b = *real_a - re;
                    *imaginary_b = *imaginary_a - im;
                    *real_a += re;
                    *imaginary_a += im;
                }
            }
            half *= 2;
        }
    }
}

/// One transform. For several, keep an `Fft`.
pub fn fft(real: &mut [f64], imaginary: &mut [f64]) {
    Fft::new(real.len()).run(real, imaginary);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sine_lands_in_its_bin() {
        let n = 64;
        let mut real: Vec<f64> = (0..n)
            .map(|i| (std::f64::consts::TAU * 5.0 * i as f64 / n as f64).sin())
            .collect();
        let mut imaginary = vec![0.0; n];
        fft(&mut real, &mut imaginary);
        for bin in 0..n / 2 {
            let size = real[bin].hypot(imaginary[bin]);
            let wanted = if bin == 5 { n as f64 / 2.0 } else { 0.0 };
            assert!((size - wanted).abs() < 1e-9, "bin {bin}: {size}");
        }
    }
}
