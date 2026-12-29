//! Measures a mix as it is made, a piece at a time, since a whole song would take up too much memory.

use std::f64::consts::{PI, TAU};

use serde::Serialize;

use crate::{Jumps, db, pitch};

/// Samples in each look at the spectrum: enough to tell a bass at 65 Hz from the sub below 60.
const SPECTRUM: usize = 16_384;
/// How far apart the looks are. Squared, windows this close add up to the same everywhere, so every
/// sample counts as much.
const STEP: usize = SPECTRUM / 4;
/// Samples in which to look for a pitch: enough for 20 Hz at 96 kHz.
const STRETCH: usize = 16_384;
/// How many of the loudest stretches may have the pitch.
const STRETCHES: usize = 4;
/// Where one band ends and the next starts, in Hz.
const EDGES: [f64; 4] = [60.0, 250.0, 2000.0, 6000.0];
/// Loudness is of 400 ms at a time, every 100 ms.
const HOPS: usize = 4;
/// Quieter parts do not count towards loudness: below this, and then this far below the rest.
const GATE: f64 = -70.0;
const RELATIVE_GATE: f64 = -10.0;

/// The level of each part of the spectrum in dB, as RMS.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Bands {
    /// Below 60 Hz.
    pub sub: Option<f64>,
    /// To 250 Hz.
    pub low: Option<f64>,
    /// To 2 kHz.
    pub mid: Option<f64>,
    /// To 6 kHz.
    pub high: Option<f64>,
    pub air: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MixReport {
    pub seconds: f64,
    pub peak_db: Option<f64>,
    /// Integrated loudness in LUFS (ITU-R BS.1770), if any of it is loud enough to count.
    pub loudness: Option<f64>,
    /// The loudest 400 ms, in LUFS.
    pub loudest: Option<f64>,
    pub bands: Bands,
    /// The average frequency, weighted by level.
    pub brightness_hz: Option<f64>,
    /// Side level relative to mid level. 0 is mono.
    pub width_percent: f64,
    /// How far the wave is off its middle, on the worse side.
    pub dc: f64,
    /// The pitch of the loudest moment that has a clear one.
    pub pitch_hz: Option<f64>,
    /// When there are sudden jumps unlike anything around them, in seconds.
    pub clicks: Vec<f64>,
    /// The level in each stretch that was asked for, as RMS in dB.
    pub parts_db: Vec<Option<f64>>,
    /// The average frequency in each of those, as `brightness_hz`. None in very short ones.
    pub parts_hz: Vec<Option<f64>>,
}

/// One stage of the filter that stands in for the ear.
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    state: [[f64; 2]; 2],
}

impl Biquad {
    fn run(&mut self, side: usize, x: f64) -> f64 {
        let s = &mut self.state[side];
        let y = self.b[0] * x + s[0];
        s[0] = self.b[1] * x - self.a[0] * y + s[1];
        s[1] = self.b[2] * x - self.a[1] * y;
        y
    }

    /// The lift of the treble, by the head.
    fn shelf(rate: f64) -> Self {
        let k = (PI * 1_681.974_450_955_533 / rate).tan();
        let q = 0.707_175_236_955_419_6;
        let high = 10f64.powf(3.999_843_853_973_347 / 20.0);
        let middle = high.powf(0.499_666_774_154_541_6);
        let a0 = 1.0 + k / q + k * k;
        Self {
            b: [
                (high + middle * k / q + k * k) / a0,
                2.0 * (k * k - high) / a0,
                (high - middle * k / q + k * k) / a0,
            ],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            state: [[0.0; 2]; 2],
        }
    }

    /// The loss of the deepest bass.
    fn high_pass(rate: f64) -> Self {
        let k = (PI * 38.135_470_876_024_44 / rate).tan();
        let q = 0.500_327_037_323_877_3;
        let a0 = 1.0 + k / q + k * k;
        Self {
            b: [1.0, -2.0, 1.0],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            state: [[0.0; 2]; 2],
        }
    }
}

/// Mean square in LUFS.
fn lufs(energy: f64) -> f64 {
    -0.691 + 10.0 * energy.max(1e-30).log10()
}

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, count) = values.fold((0.0, 0), |(s, n), v| (s + v, n + 1));
    (count > 0).then(|| sum / f64::from(count))
}

pub struct Meter {
    rate: f64,
    frames: usize,
    peak: f32,
    mid: f64,
    side: f64,
    sum: [f64; 2],
    ear: [Biquad; 2],
    /// The mean square as the ear has it in each 100 ms, and that of the one under way.
    hops: Vec<f64>,
    hop: f64,
    window: Vec<f64>,
    /// The latest samples, for the spectrum.
    recent: Vec<[f32; 2]>,
    /// The sum of both sides' power in each bin.
    power: Vec<f64>,
    /// The sum of the levels in every look, and of each by its bin.
    level: f64,
    by_bin: f64,
    /// The stretch under way and its energy, and the loudest so far, by that.
    stretch: (Vec<f64>, f64),
    loudest: Vec<(Vec<f64>, f64)>,
    jumps: [Jumps; 2],
    /// The frame that each part ends at, and the sums of squares in those begun.
    ends: Vec<usize>,
    parts: Vec<f64>,
    /// How many looks there have been, and `level` and `by_bin` of those wholly in each part.
    looks: usize,
    parts_by_bin: Vec<[f64; 2]>,
}

impl Meter {
    /// `ends` are the frames at which the stretches that `parts_db` is of end, the first starting at 0.
    pub fn new(rate: f64, ends: Vec<usize>) -> Self {
        let angle = |i: usize| TAU * i as f64 / SPECTRUM as f64;
        Self {
            rate,
            frames: 0,
            peak: 0.0,
            mid: 0.0,
            side: 0.0,
            sum: [0.0; 2],
            ear: [Biquad::shelf(rate), Biquad::high_pass(rate)],
            hops: Vec::new(),
            hop: 0.0,
            window: (0..SPECTRUM).map(|i| 0.5 - 0.5 * angle(i).cos()).collect(),
            // As if silence came before, for the first samples to be in as many looks as the rest.
            recent: vec![[0.0; 2]; SPECTRUM - STEP],
            power: vec![0.0; SPECTRUM / 2 + 1],
            level: 0.0,
            by_bin: 0.0,
            stretch: (Vec::with_capacity(STRETCH), 0.0),
            loudest: Vec::new(),
            jumps: Default::default(),
            parts: vec![0.0; ends.len()],
            looks: 0,
            parts_by_bin: vec![[0.0; 2]; ends.len()],
            ends,
        }
    }

    /// Takes more of the sound, left and right by turns.
    pub fn push(&mut self, samples: &[f32]) {
        let hop = (self.rate / 10.0).round() as usize;
        let mut part = self.ends.partition_point(|&end| end <= self.frames);
        for both in samples.as_chunks::<2>().0 {
            let [l, r] = both.map(f64::from);
            self.peak = self.peak.max(both[0].abs()).max(both[1].abs());
            let (mid, side) = ((l + r) / 2.0, (l - r) / 2.0);
            self.mid += mid * mid;
            self.side += side * side;
            for (i, x) in [l, r].into_iter().enumerate() {
                self.sum[i] += x;
                self.jumps[i].push(both[i]);
                let [shelf, high_pass] = &mut self.ear;
                let heard = high_pass.run(i, shelf.run(i, x));
                self.hop += heard * heard;
            }
            let energy = (l * l + r * r) / 2.0;
            if let Some(sum) = self.parts.get_mut(part) {
                *sum += energy;
            }

            self.recent.push(*both);
            if self.recent.len() == SPECTRUM {
                self.look();
            }
            self.stretch.0.push(mid);
            self.stretch.1 += mid * mid;
            if self.stretch.0.len() == STRETCH {
                self.keep_loudest();
            }

            self.frames += 1;
            if self.frames.is_multiple_of(hop) {
                self.hops.push(self.hop / hop as f64);
                self.hop = 0.0;
            }
            if self.ends.get(part).is_some_and(|&end| end <= self.frames) {
                part += 1;
            }
        }
    }

    fn keep_loudest(&mut self) {
        let (samples, energy) = std::mem::take(&mut self.stretch);
        // Only a clearly louder one wins, so a steady sound is measured early.
        let at = self.loudest.partition_point(|(_, e)| *e * 1.01 >= energy);
        if at < STRETCHES && energy > 0.0 {
            self.loudest.insert(at, (samples, energy));
            self.loudest.truncate(STRETCHES);
        }
    }

    /// Adds the latest samples to the spectrum. One transform does both sides, as its two halves.
    fn look(&mut self) {
        let of = |side: usize| {
            let pairs = self.recent.iter().zip(&self.window);
            pairs.map(|(s, w)| f64::from(s[side]) * w).collect()
        };
        let (mut real, mut imaginary): (Vec<f64>, Vec<f64>) = (of(0), of(1));
        tern_dsp::fft(&mut real, &mut imaginary);
        let (mut level, mut by_bin) = (0.0, 0.0);
        for (bin, sum) in self.power.iter_mut().enumerate() {
            let square = |i: usize| real[i] * real[i] + imaginary[i] * imaginary[i];
            let mirror = (SPECTRUM - bin) % SPECTRUM;
            let power = square(bin) + if mirror == bin { 0.0 } else { square(mirror) };
            *sum += power;
            if bin > 0 {
                level += power.sqrt();
                by_bin += power.sqrt() * bin as f64;
            }
        }
        self.level += level;
        self.by_bin += by_bin;
        self.looks += 1;
        // The first is of a step of sound after silence.
        let end = self.looks * STEP;
        if let Some(start) = end.checked_sub(SPECTRUM) {
            let part = self.ends.partition_point(|&e| e <= start);
            // One that sees two parts would mix them.
            if self.ends.get(part).is_some_and(|&e| end <= e)
                && let Some(sums) = self.parts_by_bin.get_mut(part)
            {
                sums[0] += level;
                sums[1] += by_bin;
            }
        }
        self.recent.drain(..STEP);
    }

    /// Integrated loudness, and that of the loudest moment.
    fn loudness(&self) -> (Option<f64>, Option<f64>) {
        let windows = self.hops.windows(HOPS.min(self.hops.len()).max(1));
        let blocks: Vec<f64> = windows
            .map(|w| w.iter().sum::<f64>() / w.len() as f64)
            .collect();
        let loudest = blocks.iter().copied().fold(0.0, f64::max);
        let heard = || blocks.iter().copied().filter(|e| lufs(*e) > GATE);
        let whole = mean(heard()).and_then(|all| {
            let gate = lufs(all) + RELATIVE_GATE;
            mean(heard().filter(|e| lufs(*e) > gate)).map(lufs)
        });
        (whole, Some(lufs(loudest)).filter(|l| *l > GATE))
    }

    pub fn finish(mut self) -> MixReport {
        let hop = (self.rate / 10.0).round() as usize;
        // What is left over counts as if silence came next. A sound of under 100 ms is all there is.
        if !self.frames.is_multiple_of(hop) {
            self.hops.push(self.hop / hop as f64);
        }
        for _ in 0..SPECTRUM / STEP {
            self.recent.resize(SPECTRUM, [0.0; 2]);
            self.look();
        }
        self.keep_loudest();

        let squares: f64 = self.window.iter().map(|w| w * w).sum();
        // Then the bins add up to the mean square of the two sides.
        let frames = self.frames.max(1) as f64;
        let scale = STEP as f64 / (2.0 * SPECTRUM as f64 * squares * frames);
        let hz = |bin: usize| bin as f64 * self.rate / SPECTRUM as f64;
        let mut bands = [0.0; EDGES.len() + 1];
        for (bin, power) in self.power.iter().enumerate() {
            bands[EDGES.partition_point(|edge| *edge <= hz(bin))] += power * scale;
        }
        let [sub, low, mid, high, air] = bands.map(|power| db(power.sqrt()));
        let starts = std::iter::once(0).chain(self.ends.iter().copied());
        let parts = starts.zip(&self.ends).zip(&self.parts);
        let parts_db: Vec<Option<f64>> = parts
            .map(|((start, end), sum)| db((sum / (end - start).max(1) as f64).sqrt()))
            .collect();
        let parts_hz = self.parts_by_bin.iter().zip(&parts_db);
        let parts_hz = parts_hz
            .map(|([level, by_bin], db)| {
                (db.is_some() && *level > 1e-3).then(|| hz(1) * by_bin / level)
            })
            .collect();
        let [left, right] = &self.jumps;
        let mut clicks = left.clicks(self.rate);
        clicks.extend(right.clicks(self.rate));
        clicks.sort_by(f64::total_cmp);
        // The same one on both sides, or nearly.
        clicks.dedup_by(|b, a| *b - *a < 0.005);
        let (loudness, loudest) = self.loudness();
        MixReport {
            seconds: self.frames as f64 / self.rate,
            peak_db: db(self.peak.into()),
            loudness,
            loudest,
            bands: Bands {
                sub,
                low,
                mid,
                high,
                air,
            },
            brightness_hz: (self.level > 1e-3).then(|| hz(1) * self.by_bin / self.level),
            width_percent: if self.mid > 1e-18 {
                100.0 * (self.side / self.mid).sqrt()
            } else {
                0.0
            },
            dc: self.sum[0].abs().max(self.sum[1].abs()) / frames,
            pitch_hz: self.loudest.iter().find_map(|(s, _)| pitch(s, self.rate)),
            clicks,
            parts_db,
            parts_hz,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    /// A sine on each side, by its level.
    fn sines(hz: f64, levels: [f64; 2], seconds: f64) -> Vec<f32> {
        let frames = 0..(RATE * seconds) as usize;
        let sine = |i: usize| (TAU * hz * i as f64 / RATE).sin();
        let pairs = frames.flat_map(|i| levels.map(|level| (level * sine(i)) as f32));
        pairs.collect()
    }

    fn measure(samples: &[f32], ends: Vec<usize>) -> MixReport {
        let mut meter = Meter::new(RATE, ends);
        for piece in samples.chunks(1000) {
            meter.push(piece);
        }
        meter.finish()
    }

    fn near(got: Option<f64>, want: f64, within: f64) {
        assert!(
            got.is_some_and(|g| (g - want).abs() < within),
            "{got:?} for {want}"
        );
    }

    #[test]
    fn loudness_is_what_the_standard_says() {
        // BS.1770: a full sine at 997 Hz on one side is -3.01.
        near(
            measure(&sines(997.0, [1.0, 0.0], 3.0), vec![]).loudness,
            -3.01,
            0.02,
        );
        // EBU 3341, 1 and 2: on both sides at -23 dB and at -33 dB.
        for level in [-23.0, -33.0] {
            let sine = sines(1000.0, [10f64.powf(level / 20.0); 2], 10.0);
            near(measure(&sine, vec![]).loudness, level, 0.1);
        }
        // EBU 3341, 3: quiet parts either side do not count.
        let part = |level: f64, seconds| sines(1000.0, [10f64.powf(level / 20.0); 2], seconds);
        let all = [part(-36.0, 10.0), part(-23.0, 60.0), part(-36.0, 10.0)].concat();
        let report = measure(&all, vec![]);
        near(report.loudness, -23.0, 0.1);
        near(report.loudest, -23.0, 0.1);
    }

    #[test]
    fn each_band_has_the_level_of_what_is_in_it() {
        for (hz, band) in [(40.0, 0), (120.0, 1), (700.0, 2), (3000.0, 3), (9000.0, 4)] {
            // Long enough that its sudden end, which is heard everywhere, counts for little.
            let report = measure(&sines(hz, [0.5; 2], 6.0), vec![]);
            let Bands {
                sub,
                low,
                mid,
                high,
                air,
            } = report.bands;
            for (i, level) in [sub, low, mid, high, air].into_iter().enumerate() {
                if i == band {
                    near(level, -9.03, 0.2);
                } else {
                    assert!(level.is_none_or(|l| l < -30.0), "{hz} Hz: {level:?} in {i}");
                }
            }
            near(report.brightness_hz, hz, hz * 0.1);
            near(
                report.pitch_hz.filter(|_| hz < 5000.0).or(Some(hz)),
                hz,
                hz * 0.005,
            );
        }
    }

    #[test]
    fn a_bass_is_not_taken_for_sub_and_a_hit_at_the_start_counts() {
        let bands = measure(&sines(73.4, [0.5; 2], 2.0), vec![]).bands;
        near(bands.low, -9.03, 0.1);
        assert!(bands.sub.unwrap() < -29.0, "{:?}", bands.sub);
        for silence in [0, 5000, 20_000] {
            let hit = sines(1000.0, [0.5; 2], 0.05);
            let mut all = vec![0.0; silence * 2];
            all.extend(hit);
            all.resize(96_000, 0.0);
            // A twentieth of a second out of one.
            near(measure(&all, vec![]).bands.mid, -9.03 - 13.01, 0.1);
        }
    }

    #[test]
    fn width_offsets_and_clicks_are_found() {
        let report = measure(&sines(300.0, [0.5; 2], 1.0), vec![]);
        assert_eq!((report.width_percent, report.clicks.len()), (0.0, 0));
        near(report.peak_db, -6.02, 0.01);
        let wide = measure(&sines(300.0, [0.5, -0.25], 1.0), vec![]);
        near(Some(wide.width_percent), 300.0, 0.01);
        let mut off = sines(100.0, [0.4; 2], 1.0);
        off[48_000..].iter_mut().for_each(|s| *s += 0.3);
        let report = measure(&off, vec![]);
        near(Some(report.dc), 0.15, 0.001);
        assert_eq!(report.clicks.len(), 1);
        near(report.clicks.first().copied(), 0.5, 0.005);
    }

    #[test]
    fn parts_are_measured_apart() {
        let all = [sines(500.0, [0.5; 2], 1.0), vec![0.0; 96_000]].concat();
        let report = measure(&all, vec![24_000, 48_000, 96_000, 200_000]);
        near(report.parts_db[0], -9.03, 0.01);
        near(report.parts_db[1], -9.03, 0.01);
        assert_eq!(report.parts_db[2..], [None, None]);
        near(Some(report.seconds), 2.0, 1e-9);
    }

    #[test]
    fn each_part_has_its_own_brightness() {
        let all = [
            sines(300.0, [0.5; 2], 2.0),
            sines(3000.0, [0.5; 2], 2.0),
            vec![0.0; 192_000],
        ];
        let report = measure(&all.concat(), vec![96_000, 192_000, 288_000]);
        near(report.parts_hz[0], 300.0, 30.0);
        near(report.parts_hz[1], 3000.0, 300.0);
        assert_eq!(report.parts_hz[2], None);
    }

    #[test]
    fn very_little_and_nothing_can_be_measured() {
        for frames in [0, 1, 100, 48_000] {
            let report = measure(&vec![0.0; frames * 2], vec![10]);
            let none = (report.peak_db, report.loudness, report.pitch_hz);
            assert_eq!(none, (None, None, None));
            assert!(report.clicks.is_empty() && report.brightness_hz.is_none());
        }
        assert!(
            measure(&sines(1000.0, [0.5; 2], 0.05), vec![])
                .loudness
                .is_some()
        );
    }
}
