/// In-place radix-2 FFT. Both slices must have the same length, a power of two.
pub fn fft(real: &mut [f64], imaginary: &mut [f64]) {
    let n = real.len();
    assert!(n.is_power_of_two() && imaginary.len() == n);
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
    let mut size = 2;
    while size <= n {
        let angle = -std::f64::consts::TAU / size as f64;
        for start in (0..n).step_by(size) {
            for k in 0..size / 2 {
                let (sin, cos) = (angle * k as f64).sin_cos();
                let (a, b) = (start + k, start + k + size / 2);
                let re = real[b] * cos - imaginary[b] * sin;
                let im = real[b] * sin + imaginary[b] * cos;
                real[b] = real[a] - re;
                imaginary[b] = imaginary[a] - im;
                real[a] += re;
                imaginary[a] += im;
            }
        }
        size *= 2;
    }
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
