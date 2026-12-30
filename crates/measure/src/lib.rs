//! Measurements that stand in for listening: `analyze` for one short sound, `compare` for two, and
//! `Meter` for a mix.

mod compare;
mod meter;
mod mixed;

pub use compare::{Comparison, Detail, Heard, aligned, compare, compare_heard, detail, from_start};
pub use meter::{Bands, Meter, MixReport};
pub use mixed::mixed;

use serde::Serialize;

/// A sound on two channels.
pub struct Audio {
    pub rate: u32,
    pub left: Vec<f32>,
    /// The same as `left` for a mono sound.
    pub right: Vec<f32>,
}

impl Audio {
    pub fn measure(&self) -> Report {
        analyze(&self.left, &self.right, self.rate)
    }

    fn mono(&self) -> Vec<f64> {
        let pairs = self.left.iter().zip(&self.right);
        pairs
            .map(|(l, r)| (f64::from(*l) + f64::from(*r)) / 2.0)
            .collect()
    }
}

/// As many samples as `window`, which fade in and out, and then silence up to `size`.
fn faded(samples: &[f64], window: usize, size: usize) -> Vec<f64> {
    let mut real = vec![0.0; size];
    for (i, (to, from)) in real[..window].iter_mut().zip(samples).enumerate() {
        let hann = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / window as f64).cos();
        *to = from * hann;
    }
    real
}

/// The power in each bin below half the rate, of as many samples as a power of two.
fn power(mut real: Vec<f64>) -> Vec<f64> {
    let size = real.len();
    let mut imaginary = vec![0.0; size];
    tern_dsp::fft(&mut real, &mut imaginary);
    (0..size / 2)
        .map(|bin| real[bin] * real[bin] + imaginary[bin] * imaginary[bin])
        .collect()
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub seconds: f64,
    pub peak_db: Option<f64>,
    pub rms_db: Option<f64>,
    /// Fundamental pitch, if the sound has a clear one.
    pub f0_hz: Option<f64>,
    /// Brightness: the average frequency, weighted by level.
    pub centroid_hz: Option<f64>,
    /// From the first sound to 90% of the peak.
    pub attack_ms: f64,
    /// From the first sound until it stays below -60 dB of the peak.
    pub length_ms: f64,
    /// Side level relative to mid level. 0 is mono.
    pub width_percent: f64,
    pub dc: f64,
    /// Sudden jumps unlike anything around them.
    pub clicks: usize,
}

pub fn db(value: f64) -> Option<f64> {
    (value > 1e-9).then(|| 20.0 * value.log10())
}

fn rms(samples: impl ExactSizeIterator<Item = f64>) -> f64 {
    let count = samples.len().max(1) as f64;
    (samples.map(|s| s * s).sum::<f64>() / count).sqrt()
}

/// `left` and `right` are the same for a mono sound.
pub fn analyze(left: &[f32], right: &[f32], rate: u32) -> Report {
    let rate = f64::from(rate);
    let pairs = left.iter().zip(right);
    let mono: Vec<f64> = pairs
        .clone()
        .map(|(l, r)| (f64::from(*l) + f64::from(*r)) / 2.0)
        .collect();
    let side: Vec<f64> = pairs
        .map(|(l, r)| (f64::from(*l) - f64::from(*r)) / 2.0)
        .collect();
    let channels = left.iter().chain(right);
    let peak = channels.fold(0.0f64, |m, s| m.max(f64::from(s.abs())));

    // Timing follows whichever channel is louder, as the peak does.
    let outline: Vec<f64> = left
        .iter()
        .zip(right)
        .map(|(l, r)| f64::from(l.abs().max(r.abs())))
        .collect();
    let loud = |s: &f64, part: f64| *s > peak * part;
    let onset = outline.iter().position(|s| loud(s, 0.001)).unwrap_or(0);
    let end = outline.iter().rposition(|s| loud(s, 0.001)).unwrap_or(0);
    let top = outline.iter().position(|s| loud(s, 0.9)).unwrap_or(onset);
    let ms = |samples: usize| samples as f64 * 1000.0 / rate;

    let mid_rms = rms(mono.iter().copied());
    let side_rms = rms(side.iter().copied());
    let start = loudest(&mono, (rate * 0.1) as usize);

    Report {
        seconds: mono.len() as f64 / rate,
        peak_db: db(peak),
        rms_db: db(mid_rms),
        f0_hz: pitch(&mono[start..], rate),
        centroid_hz: centroid(&mono[start..], rate),
        attack_ms: ms(top.saturating_sub(onset)),
        length_ms: ms(end.saturating_sub(onset)),
        width_percent: if mid_rms > 1e-9 {
            100.0 * side_rms / mid_rms
        } else {
            0.0
        },
        dc: mono.iter().sum::<f64>() / mono.len().max(1) as f64,
        clicks: clicks(left, rate).max(clicks(right, rate)),
    }
}

/// Where the loudest stretch of `window` samples starts.
fn loudest(samples: &[f64], window: usize) -> usize {
    let step = (window / 4).max(1);
    let energy = |start: usize| {
        let end = (start + window).min(samples.len());
        samples[start..end].iter().map(|s| s * s).sum::<f64>()
    };
    let mut best = (0, 0.0);
    for start in (0..samples.len()).step_by(step) {
        let value = energy(start);
        // Only a clearly louder stretch wins, so steady sounds are measured early.
        if value > best.1 * 1.01 {
            best = (start, value);
        }
    }
    best.0
}

/// The YIN method: the shortest repeat period that matches well.
fn pitch(samples: &[f64], rate: f64) -> Option<f64> {
    let max_lag = (rate / 20.0) as usize;
    let min_lag = (rate / 5000.0) as usize;
    let window = samples.len().saturating_sub(max_lag).min(4096);
    if window < 256 {
        return None;
    }
    let mut difference = vec![1.0; max_lag + 1];
    let mut total = 0.0;
    for lag in 1..=max_lag {
        let pairs = samples[..window].iter().zip(&samples[lag..lag + window]);
        let value: f64 = pairs.map(|(a, b)| (a - b) * (a - b)).sum();
        total += value;
        difference[lag] = if total > 0.0 {
            value * lag as f64 / total
        } else {
            1.0
        };
    }
    let mut lag = (min_lag.max(2)..max_lag).find(|&l| difference[l] < 0.15)?;
    while lag + 1 < max_lag && difference[lag + 1] < difference[lag] {
        lag += 1;
    }
    // Fit a parabola through the three points to find the period between samples.
    let (a, b, c) = (difference[lag - 1], difference[lag], difference[lag + 1]);
    let curve = a - 2.0 * b + c;
    let offset = if curve > 0.0 {
        0.5 * (a - c) / curve
    } else {
        0.0
    };
    Some(rate / (lag as f64 + offset))
}

fn centroid(samples: &[f64], rate: f64) -> Option<f64> {
    let size = samples.len().min(16_384);
    if size < 64 {
        return None;
    }
    let size = 1 << size.ilog2();
    let mut real: Vec<f64> = (0..size)
        .map(|i| {
            let hann = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / size as f64).cos();
            samples[i] * hann
        })
        .collect();
    let mut imaginary = vec![0.0; size];
    tern_dsp::fft(&mut real, &mut imaginary);
    let (mut weighted, mut total) = (0.0, 0.0);
    for bin in 1..size / 2 {
        let level = real[bin].hypot(imaginary[bin]);
        weighted += level * bin as f64 * rate / size as f64;
        total += level;
    }
    (total > 1e-6).then(|| weighted / total)
}

fn clicks(samples: &[f32], rate: f64) -> usize {
    let mut jumps = Jumps::default();
    samples.iter().for_each(|s| jumps.push(*s));
    jumps.clicks(rate).len()
}

/// The largest jump from one sample to the next in each block of them.
#[derive(Default)]
struct Jumps {
    last: Option<f32>,
    count: usize,
    largest: Vec<f32>,
}

impl Jumps {
    const BLOCK: usize = 64;

    fn push(&mut self, sample: f32) {
        if let Some(last) = self.last.replace(sample) {
            let jump = (sample - last).abs();
            if self.count.is_multiple_of(Self::BLOCK) {
                self.largest.push(0.0);
            }
            self.count += 1;
            if let Some(largest) = self.largest.last_mut() {
                *largest = largest.max(jump);
            }
        }
    }

    /// When there are clicks, in seconds. A jump counts when it is far bigger than any other within
    /// 50 ms, so the steps of a saw wave, which repeat, do not.
    fn clicks(&self, rate: f64) -> Vec<f64> {
        let largest = &self.largest;
        let reach = (rate * 0.05) as usize / Self::BLOCK;
        let found = (0..largest.len()).filter(|&i| {
            let near = i.saturating_sub(reach)..(i + reach + 1).min(largest.len());
            // The blocks either side may hold part of the same jump.
            let others = near.filter(|&j| j.abs_diff(i) > 1);
            let around = others.fold(0.0f32, |m, j| m.max(largest[j]));
            largest[i] > 0.05 && largest[i] > 3.0 * around
        });
        found.map(|i| (i * Self::BLOCK) as f64 / rate).collect()
    }
}

impl Report {
    pub fn to_text(&self) -> String {
        let number = |value: Option<f64>, places: usize, unit: &str| {
            value.map_or("none".to_owned(), |v| format!("{v:.places$}{unit}"))
        };
        format!(
            "duration={:.2}s peak={} rms={}\nf0={} centroid={}\nattack={:.1}ms length={:.0}ms \
             width={:.0}% dc={:.4} clicks={}",
            self.seconds,
            number(self.peak_db, 1, "dB"),
            number(self.rms_db, 1, "dB"),
            number(self.f0_hz, 1, "Hz"),
            number(self.centroid_hz, 0, "Hz"),
            self.attack_ms,
            self.length_ms,
            self.width_percent,
            self.dc,
            self.clicks
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, seconds: f64) -> Vec<f32> {
        (0..(48_000.0 * seconds) as usize)
            .map(|i| (0.5 * (std::f64::consts::TAU * hz * i as f64 / 48_000.0).sin()) as f32)
            .collect()
    }

    fn mono(samples: &[f32]) -> Report {
        analyze(samples, samples, 48_000)
    }

    #[test]
    fn a_sine_is_measured_correctly() {
        for hz in [65.4, 440.0, 2093.0] {
            let report = mono(&sine(hz, 1.0));
            let f0 = report.f0_hz.unwrap();
            assert!((f0 - hz).abs() / hz < 0.005, "{f0} for {hz}");
            let centroid = report.centroid_hz.unwrap();
            assert!((centroid - hz).abs() / hz < 0.05, "{centroid} for {hz}");
            assert!((report.peak_db.unwrap() + 6.02).abs() < 0.1);
            assert!((report.rms_db.unwrap() + 9.03).abs() < 0.1);
            assert_eq!((report.clicks, report.width_percent), (0, 0.0));
        }
    }

    #[test]
    fn a_jump_is_counted_as_a_click() {
        let mut samples = sine(100.0, 1.0);
        for value in &mut samples[24_000..] {
            *value += 0.4;
        }
        assert_eq!(mono(&samples).clicks, 1);
    }

    #[test]
    fn a_panned_sound_still_has_an_attack() {
        let mut right = sine(440.0, 1.0);
        for (i, value) in right[..4800].iter_mut().enumerate() {
            *value *= i as f32 / 4800.0;
        }
        let left: Vec<f32> = right.iter().map(|s| s * 0.2).collect();
        let report = analyze(&left, &right, 48_000);
        assert!(
            (report.attack_ms - 90.0).abs() < 3.0,
            "{}",
            report.attack_ms
        );
    }

    #[test]
    fn silence_does_not_break_anything() {
        for length in [0, 1, 48_000] {
            let report = mono(&vec![0.0; length]);
            assert_eq!(
                (report.peak_db, report.f0_hz, report.clicks),
                (None, None, 0)
            );
        }
    }
}
