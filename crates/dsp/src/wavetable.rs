//! Wavetables: single cycles, each kept in several band-limited copies so that no pitch aliases.
//!
//! Building one allocates and runs many FFTs, so do it off the audio thread. Reading is
//! real-time safe.

use crate::Fft;

/// Samples in one cycle.
pub const FRAME: usize = 2048;
/// Cycles in one table, at most.
pub const MAX_FRAMES: usize = 256;
/// Extra samples stored with each cycle: one before and two after, for the interpolation.
const GUARD: usize = 3;
/// Samples read side by side in `Reader::render`.
const LANES: usize = 8;
/// Samples in the longest copy of a cycle.
const LONGEST: usize = 8192;

/// Amplitudes of harmonic number `h`: `(sine, cosine)`.
pub type Harmonics = Box<dyn Fn(usize) -> (f64, f64)>;

/// One band-limited copy of every frame.
#[derive(Clone, Copy)]
struct Level {
    /// The highest harmonic kept.
    top: usize,
    /// Samples per cycle: as many as sixteen for the highest harmonic, or interpolating between
    /// them adds audible error.
    len: usize,
    /// Where the first frame starts in the data.
    start: usize,
}

/// Levels, then frames, then samples.
#[derive(Debug, Clone, PartialEq)]
pub enum TableData {
    Whole(Vec<f32>),
    /// In half the room, which adds noise 96 dB below the loudest. The number is what 1 stands for.
    Half(f32, Vec<i16>),
}

impl TableData {
    /// The same in half the room.
    pub fn halved(self) -> Self {
        let Self::Whole(data) = self else {
            return self;
        };
        let peak = data.iter().fold(0.0f32, |most, v| most.max(v.abs()));
        let scale = peak.max(1e-9) / f32::from(i16::MAX);
        let halves = data.iter().map(|v| (v / scale).round() as i16);
        Self::Half(scale, halves.collect())
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Whole(data) => data.len(),
            Self::Half(_, data) => data.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub struct Wavetable {
    frames: usize,
    levels: Vec<Level>,
    data: TableData,
}

fn level_tops() -> Vec<usize> {
    let mut tops = vec![FRAME / 2 - 1];
    let mut ideal = (FRAME / 2 - 1) as f64;
    while ideal > 1.0 {
        ideal /= std::f64::consts::SQRT_2;
        let top = (ideal as usize).max(1);
        if tops.last() != Some(&top) {
            tops.push(top);
        }
    }
    tops
}

/// The copies kept of so many frames, and the samples in them all.
fn levels(frames: usize) -> (Vec<Level>, usize) {
    let mut size = 0;
    let level = |top: usize| {
        let len = (top * 16).next_power_of_two().clamp(512, LONGEST);
        let start = size;
        size += (len + GUARD) * frames;
        Level { top, len, start }
    };
    (level_tops().into_iter().map(level).collect(), size)
}

impl Wavetable {
    /// One frame for each description of its harmonics.
    pub fn from_harmonics(frames: &[Harmonics]) -> Self {
        let spectra = frames.iter().map(|harmonic| {
            let mut real = vec![0.0; FRAME];
            let mut imaginary = vec![0.0; FRAME];
            for h in 1..FRAME / 2 {
                let (sine, cosine) = harmonic(h);
                real[h] = cosine * FRAME as f64 / 2.0;
                imaginary[h] = -sine * FRAME as f64 / 2.0;
            }
            (real, imaginary)
        });
        Self::build(spectra.collect())
    }

    /// Cycles of `FRAME` samples. Shorter ones are padded and extra ones ignored.
    pub fn from_frames<F: AsRef<[f32]>>(frames: &[F]) -> Self {
        let transform = Fft::new(FRAME);
        let spectra = frames.iter().take(MAX_FRAMES).map(|frame| {
            let mut real: Vec<f64> = frame.as_ref().iter().map(|v| f64::from(*v)).collect();
            real.resize(FRAME, 0.0);
            let mut imaginary = vec![0.0; FRAME];
            transform.run(&mut real, &mut imaginary);
            (real, imaginary)
        });
        Self::build(spectra.collect())
    }

    /// From the lower half of each frame's spectrum. A constant offset is dropped.
    fn build(mut spectra: Vec<(Vec<f64>, Vec<f64>)>) -> Self {
        if spectra.is_empty() {
            spectra.push((vec![0.0; FRAME], vec![0.0; FRAME]));
        }
        let frames = spectra.len();
        let (levels, size) = levels(frames);
        let transform = Fft::new(LONGEST);
        let mut data = vec![0.0; size];
        for &Level { top, len, start } in &levels {
            let size = (len + GUARD) * frames;
            // Cycles have no imaginary part, so one transform makes two: the second in that part.
            let copies = data[start..start + size].chunks_mut((len + GUARD) * 2);
            for (pair, copies) in spectra.chunks(2).zip(copies) {
                // An inverse transform is a forward one of the conjugate.
                let mut real = vec![0.0; len];
                let mut imaginary = vec![0.0; len];
                for h in 1..=top {
                    let (re, im) = (pair[0].0[h], pair[0].1[h]);
                    real[h] = re;
                    imaginary[h] = -im;
                    real[len - h] = re;
                    imaginary[len - h] = im;
                    if let Some((re, im)) = pair.get(1).map(|second| (second.0[h], second.1[h])) {
                        real[h] += im;
                        imaginary[h] += re;
                        real[len - h] -= im;
                        imaginary[len - h] += re;
                    }
                }
                transform.run(&mut real, &mut imaginary);
                for (cycle, copy) in [real, imaginary].iter().zip(copies.chunks_mut(len + GUARD)) {
                    for (i, out) in copy.iter_mut().enumerate() {
                        // The spectrum was measured over `FRAME` samples.
                        *out = (cycle[(i + len - 1) % len] / FRAME as f64) as f32;
                    }
                }
            }
        }
        Self {
            frames,
            levels,
            data: TableData::Whole(data),
        }
    }

    /// Everything in the table, for `from_data` to make the same one from.
    pub fn data(&self) -> &TableData {
        &self.data
    }

    pub fn into_data(self) -> TableData {
        self.data
    }

    /// A table built somewhere else, such as on another thread that shares no memory with this one.
    /// `None` if this is not what `data` gives. Quick: it copies nothing.
    pub fn from_data(data: TableData) -> Option<Self> {
        let frames = data.len() / levels(1).1;
        let (levels, size) = levels(frames);
        ((1..=MAX_FRAMES).contains(&frames) && size == data.len()).then_some(Self {
            frames,
            levels,
            data,
        })
    }

    /// Scales the whole table so that its loudest sample is 1.
    pub fn normalize(&mut self) {
        // The first copy has every harmonic, so it has the peak that matters.
        let end = self
            .levels
            .get(1)
            .map_or(self.data.len(), |next| next.start);
        match &mut self.data {
            TableData::Whole(data) => {
                let peak = data[..end].iter().fold(0.0f32, |p, v| p.max(v.abs()));
                if peak > 1e-9 {
                    data.iter_mut().for_each(|v| *v /= peak);
                }
            }
            TableData::Half(scale, data) => {
                let peak = data[..end].iter().map(|v| v.unsigned_abs()).max();
                if let Some(peak) = peak.filter(|p| *p > 0) {
                    *scale = 1.0 / f32::from(peak);
                }
            }
        }
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Picks the copies to use for a pitch of `step` cycles per sample. Do this once per chunk.
    pub fn reader(&self, step: f32) -> Reader<'_> {
        // The highest harmonic that stays below half the sample rate.
        let allowed = 0.5 / step.max(1e-6);
        let last = self.levels.len() - 1;
        let level = self
            .levels
            .iter()
            .position(|level| level.top as f32 <= allowed)
            .unwrap_or(last);
        // Fade to the next copy before this one stops being usable, so sweeps are smooth.
        let fade = match level.checked_sub(1) {
            Some(above) if level < last => {
                let (here, above) = (self.levels[level].top as f32, self.levels[above].top as f32);
                1.0 - ((allowed - here) / (above - here)).clamp(0.0, 1.0)
            }
            _ => 0.0,
        };
        Reader {
            table: self,
            level,
            fade,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Reader<'a> {
    table: &'a Wavetable,
    level: usize,
    fade: f32,
}

impl Reader<'_> {
    /// The highest harmonic that can be heard from these copies.
    pub fn top_harmonic(&self) -> usize {
        let blended = usize::from(self.fade >= 1.0);
        self.table.levels[self.level + blended].top
    }

    /// `phase` in 0..1 cycles, `position` in 0..1 from the first frame to the last.
    #[inline]
    pub fn sample(&self, phase: f32, position: f32) -> f32 {
        let place = position.clamp(0.0, 1.0) * (self.table.frames - 1) as f32;
        let frame = place as usize;
        let mix = place - frame as f32;

        let mut value = self.blend(frame, phase);
        if mix > 0.0 {
            value += (self.blend(frame + 1, phase) - value) * mix;
        }
        value
    }

    /// The same as `sample` for each phase and position, but much faster.
    pub fn render(&self, phases: &[f32], positions: &[f32], out: &mut [f32]) {
        let (phases, last_phases) = phases.as_chunks::<LANES>();
        let (positions, last_positions) = positions.as_chunks::<LANES>();
        let (out, last_out) = out.as_chunks_mut::<LANES>();
        for ((phase, position), out) in phases.iter().zip(positions).zip(out) {
            *out = self.lanes(phase, position);
        }
        for ((phase, position), out) in last_phases.iter().zip(last_positions).zip(last_out) {
            *out = self.sample(*phase, *position);
        }
    }

    #[inline]
    fn lanes(&self, phase: &[f32; LANES], position: &[f32; LANES]) -> [f32; LANES] {
        let top = (self.table.frames - 1) as f32;
        let mut frame = [0; LANES];
        let mut mix = [0.0; LANES];
        for i in 0..LANES {
            let place = position[i].clamp(0.0, 1.0) * top;
            frame[i] = place as usize;
            mix[i] = place - frame[i] as f32;
        }
        let mut value = self.blend_lanes(&frame, phase);
        // Only between frames is there a second one to read.
        if mix.iter().any(|m| *m > 0.0) {
            let next = frame.map(|f| (f + 1).min(self.table.frames - 1));
            let other = self.blend_lanes(&next, phase);
            for i in 0..LANES {
                value[i] += (other[i] - value[i]) * mix[i];
            }
        }
        value
    }

    #[inline]
    fn blend_lanes(&self, frame: &[usize; LANES], phase: &[f32; LANES]) -> [f32; LANES] {
        let mut value = self.read_lanes(self.level, frame, phase);
        if self.fade > 0.0 {
            let other = self.read_lanes(self.level + 1, frame, phase);
            for i in 0..LANES {
                value[i] += (other[i] - value[i]) * self.fade;
            }
        }
        value
    }

    #[inline]
    fn read_lanes(
        &self,
        level: usize,
        frame: &[usize; LANES],
        phase: &[f32; LANES],
    ) -> [f32; LANES] {
        let Some(&Level { len, start, .. }) = self.table.levels.get(level) else {
            return [0.0; LANES];
        };
        match &self.table.data {
            TableData::Whole(data) => Self::cubic(data, |v| v, len, start, frame, phase),
            TableData::Half(scale, data) => {
                let value = Self::cubic(data, f32::from, len, start, frame, phase);
                value.map(|v| v * scale)
            }
        }
    }

    #[inline]
    fn cubic<T: Copy>(
        data: &[T],
        number: impl Fn(T) -> f32,
        len: usize,
        start: usize,
        frame: &[usize; LANES],
        phase: &[f32; LANES],
    ) -> [f32; LANES] {
        let (size, limit) = (len as f32, len as f32 - 0.001);
        let mut t = [0.0; LANES];
        // The four neighbours of every lane, turned on their side.
        let mut near = [[0.0; LANES]; 4];
        for i in 0..LANES {
            let at = (phase[i] * size).clamp(0.0, limit);
            let index = at as usize;
            t[i] = at - index as f32;
            let first = start + frame[i] * (len + GUARD) + index;
            if let Some(four) = data.get(first..).and_then(|d| d.first_chunk::<4>()) {
                for (row, value) in near.iter_mut().zip(four) {
                    row[i] = number(*value);
                }
            }
        }
        let [a, b, c, d] = near;
        std::array::from_fn(|i| {
            let c1 = 0.5 * (c[i] - a[i]);
            let c2 = a[i] - 2.5 * b[i] + 2.0 * c[i] - 0.5 * d[i];
            let c3 = 0.5 * (d[i] - a[i]) + 1.5 * (b[i] - c[i]);
            ((c3 * t[i] + c2) * t[i] + c1) * t[i] + b[i]
        })
    }

    /// One frame, faded between two levels.
    #[inline]
    fn blend(&self, frame: usize, phase: f32) -> f32 {
        let value = self.read(self.level, frame, phase);
        if self.fade > 0.0 {
            value + (self.read(self.level + 1, frame, phase) - value) * self.fade
        } else {
            value
        }
    }

    /// Cubic interpolation through four samples.
    #[inline]
    fn read(&self, level: usize, frame: usize, phase: f32) -> f32 {
        let Some(&Level { len, start, .. }) = self.table.levels.get(level) else {
            return 0.0;
        };
        let at = (phase * len as f32).clamp(0.0, len as f32 - 0.001);
        let index = at as usize;
        let t = at - index as f32;
        let start = start + frame * (len + GUARD) + index;
        let four = match &self.table.data {
            TableData::Whole(data) => data.get(start..).and_then(|d| d.first_chunk()).copied(),
            TableData::Half(scale, data) => {
                let four = data.get(start..).and_then(|d| d.first_chunk::<4>());
                four.map(|f| f.map(|v| f32::from(v) * scale))
            }
        };
        let Some([a, b, c, d]) = four else {
            return 0.0;
        };
        let c1 = 0.5 * (c - a);
        let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
        let c3 = 0.5 * (d - a) + 1.5 * (b - c);
        ((c3 * t + c2) * t + c1) * t + b
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;

    /// Harmonics that differ from frame to frame, in both phases.
    fn harmonic(frame: usize, h: usize) -> (f64, f64) {
        let size = 1.0 / (h + frame) as f64;
        let odd = !h.is_multiple_of(frame + 2);
        (size, if odd { -0.3 * size } else { size })
    }

    #[test]
    fn every_copy_is_the_sum_of_its_harmonics() {
        // An odd number, so that one is transformed alone.
        let frames: Vec<Harmonics> = (0..3)
            .map(|frame| Box::new(move |h| harmonic(frame, h)) as Harmonics)
            .collect();
        let table = Wavetable::from_harmonics(&frames);
        let TableData::Whole(data) = table.data() else {
            unreachable!()
        };
        for level in &table.levels {
            for frame in 0..3 {
                for i in [0, 1, level.len / 3, level.len + GUARD - 1] {
                    let phase = (i as f64 - 1.0) / level.len as f64;
                    let wanted: f64 = (1..=level.top)
                        .map(|h| {
                            let (sine, cosine) = harmonic(frame, h);
                            let (sin, cos) = (TAU * phase * h as f64).sin_cos();
                            sine * sin + cosine * cos
                        })
                        .sum();
                    let got = data[level.start + frame * (level.len + GUARD) + i];
                    assert!((f64::from(got) - wanted).abs() < 1e-5, "{got} {wanted}");
                }
            }
        }
    }

    #[test]
    fn a_table_can_be_taken_apart_and_put_together() {
        let table = Wavetable::from_frames(&[[0.5f32; 100], [-0.5; 100]]);
        let same = Wavetable::from_data(table.data().clone()).unwrap();
        assert_eq!((same.frames(), same.data()), (2, table.data()));
        let read = |t: &Wavetable| t.reader(0.01).sample(0.3, 0.6);
        assert_eq!(read(&same), read(&table));
        let from = |data| Wavetable::from_data(TableData::Whole(data));
        assert!(from(Vec::new()).is_none());
        assert!(from(vec![0.0; table.data().len() - 1]).is_none());
    }

    #[test]
    fn a_halved_table_differs_by_less_than_can_be_heard() {
        let frames: Vec<Harmonics> = (0..5)
            .map(|frame| Box::new(move |h| harmonic(frame, h)) as Harmonics)
            .collect();
        let mut whole = Wavetable::from_harmonics(&frames);
        let mut half = Wavetable::from_harmonics(&frames);
        half = Wavetable::from_data(half.into_data().halved()).unwrap();
        whole.normalize();
        half.normalize();
        let at: Vec<f32> = (0..4001).map(|i| i as f32 / 4001.0).collect();
        for step in [0.0005, 0.003, 0.02] {
            let read = |table: &Wavetable| {
                let mut out = vec![0.0; at.len()];
                table.reader(step).render(&at, &at, &mut out);
                assert_eq!(out[4000], table.reader(step).sample(at[4000], at[4000]));
                out
            };
            let power = |v: &[f32]| v.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
            let (whole, half) = (read(&whole), read(&half));
            let apart: Vec<f32> = whole.iter().zip(&half).map(|(a, b)| a - b).collect();
            let noise = 10.0 * (power(&apart) / power(&whole)).log10();
            assert!((-120.0..-80.0).contains(&noise), "{noise}");
        }
    }
}
