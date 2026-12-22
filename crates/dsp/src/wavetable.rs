//! Wavetables: single cycles, each kept in several band-limited copies so that no pitch aliases.
//!
//! Building one allocates and runs many FFTs, so do it off the audio thread. Reading is
//! real-time safe.

use crate::fft;

/// Samples in one cycle.
pub const FRAME: usize = 2048;
/// Cycles in one table, at most.
pub const MAX_FRAMES: usize = 256;
/// Extra samples stored with each cycle: one before and two after, for the interpolation.
const GUARD: usize = 3;
/// Samples read side by side in `Reader::render`.
const LANES: usize = 8;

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

pub struct Wavetable {
    frames: usize,
    levels: Vec<Level>,
    /// Levels, then frames, then samples.
    data: Vec<f32>,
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
        let spectra = frames.iter().take(MAX_FRAMES).map(|frame| {
            let mut real: Vec<f64> = frame.as_ref().iter().map(|v| f64::from(*v)).collect();
            real.resize(FRAME, 0.0);
            let mut imaginary = vec![0.0; FRAME];
            fft(&mut real, &mut imaginary);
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
        let mut size = 0;
        let levels: Vec<Level> = level_tops()
            .into_iter()
            .map(|top| {
                let len = (top * 16).next_power_of_two().clamp(512, 8192);
                let start = size;
                size += (len + GUARD) * frames;
                Level { top, len, start }
            })
            .collect();
        let mut data = vec![0.0; size];
        for &Level { top, len, start } in &levels {
            let copies = data[start..].chunks_exact_mut(len + GUARD);
            for ((spectrum_real, spectrum_imaginary), copy) in spectra.iter().zip(copies) {
                // An inverse transform is a forward one of the conjugate.
                let mut real = vec![0.0; len];
                let mut imaginary = vec![0.0; len];
                for h in 1..=top {
                    real[h] = spectrum_real[h];
                    imaginary[h] = -spectrum_imaginary[h];
                    real[len - h] = spectrum_real[h];
                    imaginary[len - h] = spectrum_imaginary[h];
                }
                fft(&mut real, &mut imaginary);
                for (i, out) in copy.iter_mut().enumerate() {
                    // The spectrum was measured over `FRAME` samples.
                    *out = (real[(i + len - 1) % len] / FRAME as f64) as f32;
                }
            }
        }
        Self {
            frames,
            levels,
            data,
        }
    }

    /// Scales the whole table so that its loudest sample is 1.
    pub fn normalize(&mut self) {
        // The first copy has every harmonic, so it has the peak that matters.
        let end = self
            .levels
            .get(1)
            .map_or(self.data.len(), |next| next.start);
        let peak = self.data[..end].iter().fold(0.0f32, |p, v| p.max(v.abs()));
        if peak > 1e-9 {
            self.data.iter_mut().for_each(|v| *v /= peak);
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
        let data = self.table.data.as_slice();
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
                    row[i] = *value;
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
        let Some(&[a, b, c, d]) = self.table.data.get(start..start + 4) else {
            return 0.0;
        };
        let c1 = 0.5 * (c - a);
        let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
        let c3 = 0.5 * (d - a) + 1.5 * (b - c);
        ((c3 * t + c2) * t + c1) * t + b
    }
}
