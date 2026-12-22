//! A wavetable the user imported, in the compressed form that patches and Live sets embed, so
//! they never depend on the original file. Nothing here may run on the audio thread.

use base64::{Engine as _, prelude::BASE64_STANDARD};
use miniz_oxide::{deflate::compress_to_vec, inflate::decompress_to_vec_with_limit};
use serde::{Deserialize, Serialize};
use tern_dsp::{FRAME, MAX_FRAMES, Wavetable};

/// Bytes of 16-bit audio in the largest table.
const MAX_BYTES: usize = FRAME * MAX_FRAMES * 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserTable {
    pub name: String,
    /// Frames of 2048 samples: 16-bit, deflated, then base64.
    pub data: String,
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
