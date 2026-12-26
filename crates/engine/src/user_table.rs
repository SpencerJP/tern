//! A wavetable the user imported, in the compressed form that patches and Live sets embed, so
//! they never depend on the original file. Nothing here may run on the audio thread.

use base64::{Engine as _, prelude::BASE64_STANDARD};
use miniz_oxide::{deflate::compress_to_vec, inflate::decompress_to_vec_with_limit};
use serde::{Deserialize, Serialize};
use tern_dsp::{FRAME, MAX_FRAMES, Wavetable};

/// Bytes of 16-bit audio in the largest table.
const MAX_BYTES: usize = FRAME * MAX_FRAMES * 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserTable {
    pub name: String,
    /// Frames of 2048 samples: 16-bit, deflated, then base64.
    pub data: String,
}

/// One change to a table. Frames count from 0.
#[derive(Debug, Clone, PartialEq)]
pub enum FrameEdit {
    Draw { frame: usize, points: Vec<f32> },
    Harmonics { frame: usize, levels: Vec<f32> },
    Copy { frame: usize },
    Remove { frame: usize },
    Morph { count: usize },
}

/// How loud each of the first `count` harmonics of a cycle is, the loudest being 1.
pub fn harmonics(cycle: &[f32], count: usize) -> Vec<f32> {
    let mut real: Vec<f64> = cycle.iter().map(|s| f64::from(*s)).collect();
    if !real.len().is_power_of_two() {
        return vec![0.0; count];
    }
    let mut imaginary = vec![0.0; real.len()];
    tern_dsp::fft(&mut real, &mut imaginary);
    let level = |n: usize| real.get(n).map_or(0.0, |r| r.hypot(imaginary[n]));
    let levels: Vec<f64> = (1..=count).map(level).collect();
    let top = levels.iter().fold(1e-9f64, |m, l| m.max(*l));
    levels.iter().map(|l| (l / top) as f32).collect()
}

/// Cuts audio into cycles of `FRAME` samples. A file shorter than that is one cycle, stretched
/// to fit; a remainder after the last whole cycle is dropped.
fn frames(samples: &[f32]) -> Vec<f32> {
    if samples.len() >= FRAME {
        let count = (samples.len() / FRAME).min(MAX_FRAMES);
        return samples[..count * FRAME].to_vec();
    }
    (0..FRAME)
        .map(|i| {
            let at = i as f32 * samples.len() as f32 / FRAME as f32;
            let index = at as usize;
            let a = samples[index];
            let b = samples[(index + 1) % samples.len()];
            a + (b - a) * at.fract()
        })
        .collect()
}

impl UserTable {
    /// The loudest sample is scaled to full level.
    pub fn from_samples(name: &str, samples: &[f32]) -> Result<Self, String> {
        if samples.len() < 2 {
            return Err("there is no audio in it".into());
        }
        let cut = frames(samples);
        let finite = |v: &f32| if v.is_finite() { *v } else { 0.0 };
        let peak = cut.iter().map(finite).fold(0.0f32, |p, v| p.max(v.abs()));
        if peak <= 0.0 {
            return Err("it is silent".into());
        }
        let bytes: Vec<u8> = cut
            .iter()
            .flat_map(|v| ((finite(v) / peak * 32_767.0).round() as i16).to_le_bytes())
            .collect();
        Ok(Self {
            name: name.to_owned(),
            data: BASE64_STANDARD.encode(compress_to_vec(&bytes, 6)),
        })
    }

    /// The samples, -1 to 1.
    fn samples(&self) -> Result<Vec<f32>, String> {
        let bad = |what: &str| format!("wavetable \"{}\" is damaged: {what}", self.name);
        let packed = BASE64_STANDARD
            .decode(&self.data)
            .map_err(|_| bad("not base64"))?;
        let bytes = decompress_to_vec_with_limit(&packed, MAX_BYTES)
            .map_err(|_| bad("cannot unpack it"))?;
        if bytes.is_empty() || bytes.len() % (FRAME * 2) != 0 {
            return Err(bad("not a whole number of frames"));
        }
        Ok(bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 32_767.0)
            .collect())
    }

    /// The samples of each frame.
    pub fn frames(&self) -> Result<Vec<Vec<f32>>, String> {
        let samples = self.samples()?;
        Ok(samples.chunks(FRAME).map(<[f32]>::to_vec).collect())
    }

    /// A copy with one change made to it. The loudest sample of the whole table is at full level.
    pub fn edited(&self, edit: &FrameEdit) -> Result<Self, String> {
        let mut frames = self.frames()?;
        let count = frames.len();
        let missing = move |at: usize| format!("there is no frame {}; there are {count}", at + 1);
        match edit {
            FrameEdit::Draw { frame, points } => {
                if points.len() < 2 || points.len() > FRAME {
                    return Err(format!("a drawing has 2 to {FRAME} points"));
                }
                let to = frames.get_mut(*frame).ok_or_else(|| missing(*frame))?;
                // The drawing is one cycle, so its end leads back to its start.
                for (i, sample) in to.iter_mut().enumerate() {
                    let at = i as f32 * points.len() as f32 / FRAME as f32;
                    let index = at as usize;
                    let (a, b) = (points[index], points[(index + 1) % points.len()]);
                    *sample = (a + (b - a) * at.fract()).clamp(-1.0, 1.0);
                }
            }
            FrameEdit::Harmonics { frame, levels } => {
                if levels.is_empty() || levels.len() > FRAME / 2 {
                    return Err(format!("there can be 1 to {} harmonics", FRAME / 2));
                }
                let to = frames.get_mut(*frame).ok_or_else(|| missing(*frame))?;
                for (i, sample) in to.iter_mut().enumerate() {
                    let turn = std::f64::consts::TAU * i as f64 / FRAME as f64;
                    let sum: f64 = levels
                        .iter()
                        .enumerate()
                        .map(|(n, level)| f64::from(*level) * (turn * (n + 1) as f64).sin())
                        .sum();
                    *sample = sum as f32;
                }
                // Sines add up past full level; the shape matters, not the height.
                let peak = to.iter().fold(0.0f32, |m, s| m.max(s.abs()));
                if peak > 1.0 {
                    to.iter_mut().for_each(|s| *s /= peak);
                }
            }
            FrameEdit::Copy { frame } => {
                let copy = frames.get(*frame).ok_or_else(|| missing(*frame))?.clone();
                if count == MAX_FRAMES {
                    return Err(format!("a table has at most {MAX_FRAMES} frames"));
                }
                frames.insert(frame + 1, copy);
            }
            FrameEdit::Remove { frame } => {
                if count == 1 {
                    return Err("a table needs a frame".into());
                }
                if *frame >= count {
                    return Err(missing(*frame));
                }
                frames.remove(*frame);
            }
            // The frames there are become stops, with even steps from each to the next.
            FrameEdit::Morph { count: wanted } => {
                if !(2..=MAX_FRAMES).contains(wanted) {
                    return Err(format!("morph to 2 to {MAX_FRAMES} frames"));
                }
                if count < 2 {
                    return Err("morphing needs two frames to go between".into());
                }
                frames = (0..*wanted)
                    .map(|i| {
                        let at = i as f32 * (count - 1) as f32 / (wanted - 1) as f32;
                        let from = (at as usize).min(count - 2);
                        let t = at - from as f32;
                        let pairs = frames[from].iter().zip(&frames[from + 1]);
                        pairs.map(|(a, b)| a + (b - a) * t).collect()
                    })
                    .collect();
            }
        }
        Self::from_samples(&self.name, &frames.concat())
    }

    /// Ready to hand to the engine. Takes a moment for large tables.
    pub fn build(&self) -> Result<Box<Wavetable>, String> {
        let samples = self.samples()?;
        let cycles = samples.as_chunks::<FRAME>().0;
        let mut table = Wavetable::from_frames(cycles);
        table.normalize();
        Ok(Box::new(table))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(length: usize, cycles: usize) -> Vec<f32> {
        (0..length)
            .map(|i| (std::f32::consts::TAU * (i * cycles) as f32 / length as f32).sin() * 0.5)
            .collect()
    }

    #[test]
    fn long_files_are_cut_into_frames() {
        let table = UserTable::from_samples("two", &sine(FRAME * 2 + 100, 2)).unwrap();
        assert_eq!(table.build().unwrap().frames(), 2);
        let table = UserTable::from_samples("big", &sine(FRAME * 300, 300)).unwrap();
        assert_eq!(table.build().unwrap().frames(), MAX_FRAMES);
    }

    #[test]
    fn a_short_file_is_one_full_level_cycle() {
        let table = UserTable::from_samples("short", &sine(600, 1))
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(table.frames(), 1);
        let value = table.reader(0.001).sample(0.25, 0.0);
        assert!((value - 1.0).abs() < 0.01, "{value}");
    }

    #[test]
    fn frames_can_be_drawn_built_from_harmonics_and_morphed() {
        let table = UserTable::from_samples("mine", &sine(FRAME, 1)).unwrap();
        let square = FrameEdit::Draw {
            frame: 0,
            points: vec![1.0, 1.0, -1.0, -1.0],
        };
        let drawn = table.edited(&square).unwrap().frames().unwrap();
        assert!(drawn[0][100] > 0.99 && drawn[0][FRAME * 5 / 8] < -0.99);

        let third = FrameEdit::Harmonics {
            frame: 0,
            levels: vec![0.0, 0.0, 1.0],
        };
        let frames = table.edited(&third).unwrap().frames().unwrap();
        let found = harmonics(&frames[0], 4);
        assert!(found[2] > 0.99 && found[0] < 0.01, "{found:?}");

        let two = table.edited(&FrameEdit::Copy { frame: 0 }).unwrap();
        let two = two
            .edited(&FrameEdit::Draw {
                frame: 1,
                points: vec![0.0, 0.0],
            })
            .unwrap();
        let morphed = two.edited(&FrameEdit::Morph { count: 5 }).unwrap();
        let frames = morphed.frames().unwrap();
        assert_eq!(frames.len(), 5);
        // A quarter of a cycle in is the sine's top, halfway through the morph to silence.
        assert!((frames[2][FRAME / 4] - 0.5).abs() < 0.01);
        let one = morphed.edited(&FrameEdit::Remove { frame: 4 }).unwrap();
        assert_eq!(one.frames().unwrap().len(), 4);

        for bad in [
            FrameEdit::Remove { frame: 0 },
            FrameEdit::Copy { frame: 1 },
            FrameEdit::Morph { count: 8 },
            FrameEdit::Draw {
                frame: 0,
                points: vec![0.0],
            },
            FrameEdit::Harmonics {
                frame: 0,
                levels: Vec::new(),
            },
        ] {
            assert!(table.edited(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn any_damage_is_an_error_or_a_table_but_never_a_panic() {
        let good = UserTable::from_samples("mine", &sine(FRAME * 2, 2)).unwrap();
        let mut random = tern_dsp::Random::new(11);
        for _ in 0..300 {
            let mut table = good.clone();
            let mut data = table.data.into_bytes();
            let at = (random.next_value() * data.len() as f32) as usize % data.len();
            match (random.next_value() * 3.0) as usize {
                0 => data[at] = b'A' + (random.next_value() * 26.0) as u8,
                1 => data.truncate(at),
                _ => data.insert(at, b'='),
            }
            table.data = String::from_utf8_lossy(&data).into_owned();
            let _ = table.build();
        }
    }

    #[test]
    fn empty_and_damaged_tables_are_errors() {
        assert!(UserTable::from_samples("x", &[]).is_err());
        assert!(UserTable::from_samples("x", &[0.0; 4096]).is_err());
        for data in ["", "!!!", "aGVsbG8="] {
            let table = UserTable {
                name: "x".into(),
                data: data.into(),
            };
            assert!(table.build().is_err(), "{data}");
        }
    }
}
