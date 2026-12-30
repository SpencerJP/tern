//! Whether a recording seems to be several sounds at once.

use crate::{Audio, faded, power};

const RATE: f64 = 48_000.0;
const SIZE: usize = 2048;
const HOP: usize = 480;
/// Where one band ends and the next starts, in Hz.
const EDGES: [f64; 7] = [30.0, 120.0, 300.0, 800.0, 2500.0, 6000.0, 16_000.0];
const BANDS: usize = EDGES.len() - 1;
/// Samples that are looked at together for a pitch.
const LOOK: usize = 4800;

/// True if it is likely a mix, for which `compare` means little. The numbers were found by trying
/// Tern's presets, one at a time as notes, chords and tunes, against mixes of them and whole songs.
/// All full mixes were found, and nineteen in twenty stretches of songs, but also one in twenty
/// single sounds. Bass and drums alone, or chords and a tune without drums, are missed a third of
/// the time. So say that it may be one. `audio` is at 48 kHz.
pub fn mixed(audio: &Audio) -> bool {
    let mono = audio.mono();
    let peak = mono.iter().fold(0.0f64, |m, s| m.max(s.abs()));
    if mono.len() < 4 * SIZE || peak < 1e-4 {
        return false;
    }
    let mut levels: [Vec<f64>; BANDS] = Default::default();
    for look in mono.windows(SIZE).step_by(HOP) {
        let power = power(faded(look, SIZE, SIZE));
        let bin = |hz: f64| (hz * SIZE as f64 / RATE).ceil() as usize;
        for (level, edges) in levels.iter_mut().zip(EDGES.windows(2)) {
            level.push(power[bin(edges[0])..bin(edges[1])].iter().sum());
        }
    }
    let sums = levels.each_ref().map(|l| l.iter().sum::<f64>());
    let total = sums.iter().sum::<f64>();
    let share = sums.map(|sum| 10.0 * (sum / total + 1e-9).log10());

    // A mix has both ends, and at most one band without anything.
    let mut quiet = share;
    quiet.sort_by(f64::total_cmp);
    let low = share[0].max(share[1]);
    let high = share[4].max(share[5]);
    if low < -20.0 || high < -26.0 || quiet[1] < -28.0 {
        return false;
    }
    // Its bands come and go by themselves. Those of one sound mostly rise and fall together.
    for level in &mut levels {
        let top = level.iter().fold(0.0f64, |m, v| m.max(*v));
        for value in level {
            *value = (10.0 * (*value / top + 1e-9).log10()).max(-40.0);
        }
    }
    let heard: Vec<&Vec<f64>> = (0..BANDS)
        .filter(|b| share[*b] > -35.0)
        .map(|b| &levels[b])
        .collect();
    let apart = (0..heard.len()).any(|i| (0..i).any(|j| together(heard[i], heard[j]) < 0.3));
    // It has a pitch, but never as plainly as one note.
    apart && (0.6..0.97).contains(&clearness(&mono, peak))
}

/// How much two outlines go up and down together, from -1 to 1.
fn together(a: &[f64], b: &[f64]) -> f64 {
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let (x, y) = (mean(a), mean(b));
    let (mut both, mut one, mut other) = (0.0, 0.0, 0.0);
    for (a, b) in a.iter().zip(b) {
        both += (a - x) * (b - y);
        one += (a - x) * (a - x);
        other += (b - y) * (b - y);
    }
    // A steady band says nothing.
    if one * other > 0.0 {
        both / (one * other).sqrt()
    } else {
        1.0
    }
}

/// How well the sound repeats itself at its best period, up to 1: the middle one of all looks.
fn clearness(mono: &[f64], peak: f64) -> f64 {
    let size = (2 * LOOK).next_power_of_two();
    // The transform of the power is the autocorrelation.
    let repeats = |look: &[f64]| {
        let half = power(faded(look, LOOK, size));
        let mut real = vec![0.0; size];
        real[..size / 2].copy_from_slice(&half);
        for bin in 1..size / 2 {
            real[size - bin] = half[bin];
        }
        tern_dsp::fft(&mut real, &mut vec![0.0; size]);
        let whole = real[0].max(1e-30);
        real.truncate(LOOK / 2);
        real.iter_mut().for_each(|v| *v /= whole);
        real
    };
    // Looks fade in and out, which makes any later repeat seem less alike.
    let steady = repeats(&[1.0; LOOK]);
    let mut found: Vec<f64> = mono
        .windows(LOOK)
        .step_by(LOOK / 2)
        .filter(|look| look.iter().map(|s| s * s).sum::<f64>() / LOOK as f64 > 1e-5 * peak * peak)
        .map(|look| {
            // From 2000 Hz down to 30.
            let lags = repeats(look).into_iter().zip(&steady).skip(24).take(1576);
            lags.fold(0.0f64, |m, (v, f)| m.max(v / f.max(0.05)))
        })
        .collect();
    found.sort_by(f64::total_cmp);
    found.get(found.len() / 2).copied().unwrap_or(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Adds a saw wave that is struck every `every` seconds and falls in `fall`.
    fn saw(out: &mut [f64], hz: f64, every: f64, fall: f64, gain: f64) {
        for (i, out) in out.iter_mut().enumerate() {
            let t = i as f64 / RATE;
            let wave = 2.0 * (t * hz).fract() - 1.0;
            *out += gain * wave * (-(t % every) / fall).exp();
        }
    }

    /// Adds a hat every `every` seconds, from `late` on.
    fn hats(out: &mut [f64], every: f64, late: f64) {
        let (mut state, mut last) = (1u32, 0.0);
        for (i, out) in out.iter_mut().enumerate() {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let new = f64::from(state) / f64::from(u32::MAX) - 0.5;
            let t = i as f64 / RATE - late;
            if t >= 0.0 {
                // The difference has little but highs.
                *out += 0.3 * (new - last) * (-(t % every) / 0.02).exp();
            }
            last = new;
        }
    }

    fn audio(samples: &[f64]) -> Audio {
        let left: Vec<f32> = samples.iter().map(|s| *s as f32).collect();
        Audio {
            rate: 48_000,
            right: left.clone(),
            left,
        }
    }

    #[test]
    fn a_band_is_told_from_one_of_its_players() {
        let mut band = vec![0.0; 96_000];
        saw(&mut band, 110.0, 0.5, 0.2, 0.3);
        assert!(!mixed(&audio(&band)));
        hats(&mut band, 0.25, 0.125);
        for hz in [220.0, 277.2, 329.6] {
            saw(&mut band, hz, 2.0, 9.0, 0.15);
        }
        assert!(mixed(&audio(&band)));

        let mut alone = vec![0.0; 96_000];
        hats(&mut alone, 0.25, 0.0);
        assert!(!mixed(&audio(&alone)));
        for length in [0, 1, 9_000, 48_000] {
            assert!(!mixed(&audio(&vec![0.0; length])));
        }
    }
}
