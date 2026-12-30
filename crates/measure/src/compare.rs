//! How alike two sounds are: what `analyze` cannot say, because it looks at one.

use serde::Serialize;

use crate::{Audio, Report, faded, power};

/// Both sounds are brought to this rate, so that slices and bands mean the same for each.
const RATE: f64 = 48_000.0;
/// Samples in one slice of time, and how far apart the slices start.
const SIZE: usize = 2048;
const HOP: usize = 512;
/// Frequency bands, spaced evenly by ear.
const BANDS: usize = 48;
/// Sound this far below the loudest band counts as silence.
const FLOOR: f64 = -60.0;

#[derive(Debug, Serialize)]
pub struct Comparison {
    /// 100 for the same sound.
    pub score: f64,
    /// The average difference between the spectra over time, levels matched. What matters most.
    pub spectrum_db: f64,
    /// The average difference between the loudness outlines, levels matched.
    pub outline_db: f64,
    // The rest say which way to go: the first sound against the second.
    pub level_db: Option<f64>,
    pub pitch_semitones: Option<f64>,
    pub brightness_percent: Option<f64>,
    pub attack_ms: f64,
    pub length_ms: f64,
    pub width_percent: f64,
}

/// Each slice's level in each band, in dB below the loudest band of the whole sound, and each
/// slice's overall level likewise.
struct Picture {
    bands: Vec<[f64; BANDS]>,
    outline: Vec<f64>,
}

/// The same sound at `RATE`, by a windowed sinc.
fn resample(samples: Vec<f64>, rate: f64) -> Vec<f64> {
    if rate == RATE || samples.is_empty() {
        return samples;
    }
    const REACH: i64 = 16;
    // Going down, nothing above the new limit may be left to fold back.
    let cut = (RATE / rate).min(1.0);
    let length = (samples.len() as f64 * RATE / rate) as usize;
    (0..length)
        .map(|i| {
            let at = i as f64 * rate / RATE;
            let near = at as i64;
            (near - REACH + 1..=near + REACH)
                .filter_map(|j| {
                    let sample = samples.get(usize::try_from(j).ok()?)?;
                    let x = std::f64::consts::PI * (at - j as f64);
                    let sinc = if x == 0.0 {
                        1.0
                    } else {
                        (x * cut).sin() / (x * cut)
                    };
                    let window = 0.5 + 0.5 * (x / REACH as f64).cos();
                    Some(sample * sinc * cut * window)
                })
                .sum()
        })
        .collect()
}

/// Where a sound starts.
fn onset(mono: &[f64]) -> usize {
    let peak = mono.iter().fold(0.0f64, |m, s| m.max(s.abs()));
    mono.iter()
        .position(|s| s.abs() > peak * 0.001)
        .unwrap_or(0)
}

/// Both sounds from where they start, and the first for no longer than the second: a recording that is
/// cut off does not say what came after. Silence before a sound would also move the stretches that
/// `Report` measures. Both are at the same rate.
pub fn aligned(sound: Audio, recording: Audio) -> (Audio, Audio) {
    let recording = from_start(recording);
    let mut sound = from_start(sound);
    sound.left.truncate(recording.left.len());
    sound.right.truncate(recording.right.len());
    (sound, recording)
}

/// A sound without the silence before it.
pub fn from_start(mut audio: Audio) -> Audio {
    let from = onset(&audio.mono());
    audio.left.drain(..from);
    audio.right.drain(..from);
    audio
}

/// Where a band begins, in Hz.
fn edge(band: usize) -> f64 {
    30.0 * (16_000.0f64 / 30.0).powf(band as f64 / BANDS as f64)
}

fn picture(audio: &Audio) -> Picture {
    let mono = resample(audio.mono(), f64::from(audio.rate));
    // Sounds are lined up where they start, so a late start is not a difference.
    let onset = onset(&mono);
    let (mut bands, mut outline) = (Vec::new(), Vec::new());
    for start in (onset..mono.len()).step_by(HOP) {
        let real = faded(&mono[start..], SIZE, SIZE);
        let energy = real.iter().map(|s| s * s).sum::<f64>();
        let power = power(real);
        bands.push(std::array::from_fn(|band| {
            let bin = |hz: f64| (hz * SIZE as f64 / RATE).round() as usize;
            let low = bin(edge(band)).min(SIZE / 2 - 1);
            // Low bands are narrower than a bin, and share one.
            let high = bin(edge(band + 1)).clamp(low + 1, SIZE / 2);
            power[low..high].iter().sum::<f64>()
        }));
        outline.push(energy);
    }
    let below = |values: &mut dyn Iterator<Item = &mut f64>, top: f64| {
        for value in values {
            *value = if top > 0.0 && *value > 0.0 {
                (10.0 * (*value / top).log10()).max(FLOOR)
            } else {
                FLOOR
            };
        }
    };
    let top = bands.iter().flatten().fold(0.0f64, |m, v| m.max(*v));
    below(&mut bands.iter_mut().flatten(), top);
    let loudest = outline.iter().fold(0.0f64, |m, v| m.max(*v));
    below(&mut outline.iter_mut(), loudest);
    Picture { bands, outline }
}

/// The average difference in dB, over the places where either sound has something.
fn distance(pairs: impl Iterator<Item = (f64, f64)>) -> f64 {
    let heard = pairs.filter(|(a, b)| a.max(*b) > FLOOR);
    let (sum, count) = heard.fold((0.0, 0.0), |(sum, count), (a, b)| {
        // Loud parts matter more than what is barely there.
        let weight = 1.0 - a.max(b) / FLOOR;
        (sum + weight * (a - b).abs(), count + weight)
    });
    if count > 0.0 { sum / count } else { 0.0 }
}

/// What is needed of a sound to compare it, for one that is compared with many.
pub struct Heard {
    picture: Picture,
    report: Report,
}

impl Heard {
    pub fn new(audio: &Audio) -> Self {
        Self {
            picture: picture(audio),
            report: audio.measure(),
        }
    }
}

/// How far the first sound is above or below the second in a few bands, as time goes by.
#[derive(Debug, Serialize)]
pub struct Detail {
    /// Where each band ends.
    pub hz: Vec<f64>,
    pub rows: Vec<Moment>,
}

#[derive(Debug, Serialize)]
pub struct Moment {
    /// Seconds from where the sounds start.
    pub from: f64,
    /// In dB for each band, levels matched as the score has them. None where both are near silent.
    pub db: Vec<Option<f64>>,
}

/// Moments that a comparison is told in, and bands of the picture to one that is told.
const MOMENTS: usize = 16;
const TOLD: usize = 8;
/// What is below this is not worth telling of.
const FAINT: f64 = -50.0;

pub fn detail(a: &Audio, b: &Audio) -> Detail {
    let (one, two) = (picture(a), picture(b));
    let slices = one.bands.len().max(two.bands.len());
    let ends = |i: usize| i * slices / MOMENTS;
    // The average power of a patch of the picture, in dB.
    let level = |p: &Picture, times: std::ops::Range<usize>, low: usize| {
        let count = (times.len() * TOLD) as f64;
        let slices = times.filter_map(|t| p.bands.get(t));
        let powers = slices
            .flat_map(|s| &s[low..low + TOLD])
            .map(|db| 10f64.powf(db / 10.0));
        (10.0 * (powers.sum::<f64>() / count).log10()).max(FLOOR)
    };
    let rows = (0..MOMENTS)
        .filter(|&i| ends(i) < ends(i + 1))
        .map(|i| Moment {
            from: (ends(i) * HOP) as f64 / RATE,
            db: (0..BANDS)
                .step_by(TOLD)
                .map(|low| {
                    let of = |p| level(p, ends(i)..ends(i + 1), low);
                    let (x, y) = (of(&one), of(&two));
                    (x.max(y) > FAINT).then_some(x - y)
                })
                .collect(),
        });
    Detail {
        rows: rows.collect(),
        hz: (TOLD..=BANDS).step_by(TOLD).map(edge).collect(),
    }
}

pub fn compare(a: &Audio, b: &Audio) -> Comparison {
    compare_heard(&Heard::new(a), &Heard::new(b))
}

pub fn compare_heard(a: &Heard, b: &Heard) -> Comparison {
    let (one, two) = (&a.picture, &b.picture);
    let slices = one.outline.len().max(two.outline.len());
    // Past the end of the shorter sound there is silence.
    let band = |p: &Picture, t: usize, i: usize| p.bands.get(t).map_or(FLOOR, |s| s[i]);
    let level = |p: &Picture, t: usize| p.outline.get(t).copied().unwrap_or(FLOOR);
    let spectrum_db = distance(
        (0..slices)
            .flat_map(|t| (0..BANDS).map(move |i| (t, i)))
            .map(|(t, i)| (band(one, t, i), band(two, t, i))),
    );
    let outline_db = distance((0..slices).map(|t| (level(one, t), level(two, t))));

    let (x, y) = (&a.report, &b.report);
    let pitch_semitones = x.f0_hz.zip(y.f0_hz).map(|(x, y)| 12.0 * (x / y).log2());
    // Silence is nothing like a sound, whatever their shapes.
    let one_silent = x.peak_db.is_none() != y.peak_db.is_none();
    let mut comparison = Comparison {
        score: 0.0,
        spectrum_db,
        outline_db,
        level_db: x.rms_db.zip(y.rms_db).map(|(x, y)| x - y),
        pitch_semitones,
        brightness_percent: x
            .centroid_hz
            .zip(y.centroid_hz)
            .map(|(x, y)| 100.0 * (x / y - 1.0)),
        attack_ms: x.attack_ms - y.attack_ms,
        length_ms: x.length_ms - y.length_ms,
        width_percent: x.width_percent - y.width_percent,
    };
    if !one_silent {
        comparison.score = comparison.nearness().max(0.0);
    }
    comparison
}

impl Comparison {
    /// The score, but for two sounds with nothing in common it goes on below 0, so that of two bad ones
    /// the better is known. It does not see that one of them is silent.
    pub fn nearness(&self) -> f64 {
        let pitch = self.pitch_semitones.map_or(0.0, |p| p.abs().min(12.0));
        100.0 - (3.0 * self.spectrum_db + 1.5 * self.outline_db + 4.0 * pitch)
    }

    pub fn to_text(&self) -> String {
        let signed = |value: Option<f64>, places: usize, unit: &str| {
            value.map_or("none".to_owned(), |v| format!("{v:+.places$}{unit}"))
        };
        format!(
            "score={:.1} spectrum={:.1}dB outline={:.1}dB\n\
             first against second: level={} pitch={} brightness={} attack={:+.0}ms \
             length={:+.0}ms width={:+.0}%",
            self.score,
            self.spectrum_db,
            self.outline_db,
            signed(self.level_db, 1, "dB"),
            signed(self.pitch_semitones, 2, "st"),
            signed(self.brightness_percent, 0, "%"),
            self.attack_ms,
            self.length_ms,
            self.width_percent,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone made of its first `partials` harmonics, fading in over `attack` seconds.
    fn tone(rate: u32, hz: f64, partials: u32, attack: f64, gain: f64) -> Audio {
        let samples: Vec<f32> = (0..rate)
            .map(|i| {
                let t = f64::from(i) / f64::from(rate);
                let wave: f64 = (1..=partials)
                    .map(|n| (std::f64::consts::TAU * hz * f64::from(n) * t).sin() / f64::from(n))
                    .sum();
                (gain * wave * (t / attack).min(1.0)) as f32
            })
            .collect();
        Audio {
            rate,
            right: samples.clone(),
            left: samples,
        }
    }

    #[test]
    fn the_same_sound_scores_full_marks_at_any_level_or_rate() {
        let saw = tone(48_000, 110.0, 20, 0.01, 0.3);
        assert!(compare(&saw, &saw).score > 99.9);
        let quieter = compare(&tone(48_000, 110.0, 20, 0.01, 0.15), &saw);
        assert!(quieter.score > 99.0, "{}", quieter.to_text());
        assert!((quieter.level_db.unwrap() + 6.02).abs() < 0.1);
        let other_rate = compare(&tone(44_100, 110.0, 20, 0.01, 0.3), &saw);
        assert!(other_rate.score > 90.0, "{}", other_rate.to_text());
    }

    #[test]
    fn a_closer_sound_scores_higher_and_says_which_way_it_differs() {
        let target = tone(48_000, 110.0, 20, 0.01, 0.3);
        let against =
            |partials, attack, hz| compare(&tone(48_000, hz, partials, attack, 0.3), &target);
        let dull = against(2, 0.01, 110.0);
        let nearer = against(10, 0.01, 110.0);
        assert!(dull.score + 5.0 < nearer.score);
        assert!(nearer.score < 99.0);
        assert!(dull.brightness_percent.unwrap() < -30.0);
        let slow = against(20, 0.4, 110.0);
        assert!(
            slow.score < 95.0 && slow.attack_ms > 250.0,
            "{}",
            slow.to_text()
        );
        let sharp = against(20, 0.01, 116.54);
        assert!((sharp.pitch_semitones.unwrap() - 1.0).abs() < 0.05);
        assert!(sharp.score < 95.0);
    }

    #[test]
    fn what_a_recording_leaves_out_is_not_a_difference() {
        let whole = tone(48_000, 110.0, 20, 0.01, 0.3);
        let late = |mut audio: Audio, by: usize, length: usize| {
            for channel in [&mut audio.left, &mut audio.right] {
                channel.splice(0..0, vec![0.0; by]);
                channel.truncate(length);
            }
            audio
        };
        let short = || late(tone(48_000, 110.0, 20, 0.01, 0.3), 700, 20_000);
        assert!(compare(&whole, &short()).score < 80.0);
        let (cut, short) = aligned(whole, short());
        assert_eq!(cut.left.len(), short.left.len());
        let same = compare(&cut, &short);
        assert!(same.score > 99.9, "{}", same.to_text());
        assert!(
            same.brightness_percent.unwrap().abs() < 0.1,
            "{}",
            same.to_text()
        );
        // One that is over before the recording is stays as it is.
        let brief = late(tone(48_000, 110.0, 20, 0.01, 0.3), 0, 9_000);
        assert!(aligned(brief, short).0.left.len() > 8_900);
        let none = || Audio {
            rate: 48_000,
            left: vec![],
            right: vec![],
        };
        assert!(aligned(none(), none()).0.left.is_empty());
    }

    #[test]
    fn detail_says_when_and_where_two_sounds_differ() {
        // The same low tone, and a high one that only the first has, in its second half.
        let sound = |high: f64| {
            let low = tone(48_000, 110.0, 1, 0.01, 0.3);
            let mut samples = low.left;
            for (i, s) in samples.iter_mut().enumerate().skip(24_000) {
                let t = i as f64 / 48_000.0;
                *s += (high * (std::f64::consts::TAU * 3000.0 * t).sin()) as f32;
            }
            Audio {
                rate: 48_000,
                right: samples.clone(),
                left: samples,
            }
        };
        let found = detail(&sound(0.1), &sound(0.01));
        assert_eq!((found.rows.len(), found.hz.len()), (16, 6));
        let band = found.hz.iter().position(|hz| *hz > 3000.0).unwrap();
        let low = found.hz.iter().position(|hz| *hz > 110.0).unwrap();
        for row in &found.rows {
            assert!(row.db[low].unwrap().abs() < 1.0, "{row:?}");
            match row.db[band] {
                Some(db) if row.from > 0.55 => assert!((db - 20.0).abs() < 1.0, "{row:?}"),
                Some(db) => assert!(row.from > 0.4 || db.abs() < 1.0, "{row:?}"),
                None => assert!(row.from < 0.5, "{row:?}"),
            }
        }
        let none = tone(48_000, 110.0, 1, 0.01, 0.0);
        assert!(
            detail(&none, &none)
                .rows
                .iter()
                .all(|r| r.db.iter().all(Option::is_none))
        );
    }

    #[test]
    fn silence_is_unlike_a_sound() {
        let silent = tone(48_000, 110.0, 1, 0.01, 0.0);
        assert_eq!(
            compare(&silent, &tone(48_000, 110.0, 1, 0.01, 0.3)).score,
            0.0
        );
        assert!(compare(&silent, &silent).score > 99.9);
    }
}
