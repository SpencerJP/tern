//! A recording the user imported for the noise source, in the compressed form that patches and
//! Live sets embed, so they never depend on the original file. Nothing here may run on the audio
//! thread.

use base64::{Engine as _, prelude::BASE64_STANDARD};
use miniz_oxide::{deflate::compress_to_vec, inflate::decompress_to_vec_with_limit};
use serde::{Deserialize, Serialize};

/// About eleven seconds at 44.1 kHz. Anything longer is cut short.
pub const MAX_SAMPLES: usize = 480_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserSample {
    pub name: String,
    /// Samples a second.
    pub rate: u32,
    /// 1 or 2.
    pub channels: u8,
    /// 16-bit samples, the channels taking turns, deflated, then base64.
    pub data: String,
}

/// A recording ready to play. Both channels are as long as each other.
#[derive(Debug)]
pub struct Sample {
    pub rate: f32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl UserSample {
    /// Keeps the level it was recorded at. A recording with identical channels is stored once.
    pub fn from_channels(
        name: &str,
        rate: u32,
        left: &[f32],
        right: &[f32],
    ) -> Result<Self, String> {
        let length = left.len().min(right.len()).min(MAX_SAMPLES);
        if length == 0 || rate == 0 {
            return Err("there is no audio in it".into());
        }
        let (left, right) = (&left[..length], &right[..length]);
        let channels: u8 = if left == right { 1 } else { 2 };
        let pcm = |v: f32| {
            let v = if v.is_finite() { v } else { 0.0 };
            ((v.clamp(-1.0, 1.0) * 32_767.0).round() as i16).to_le_bytes()
        };
        let bytes: Vec<u8> = (0..length)
            .flat_map(|i| [left[i], right[i]].into_iter().take(usize::from(channels)))
            .flat_map(pcm)
            .collect();
        Ok(Self {
            name: name.to_owned(),
            rate,
            channels,
            data: BASE64_STANDARD.encode(compress_to_vec(&bytes, 6)),
        })
    }

    /// Ready to hand to the engine.
    pub fn build(&self) -> Result<Box<Sample>, String> {
        let bad = |what: &str| format!("sample \"{}\" is damaged: {what}", self.name);
        let channels = usize::from(self.channels);
        if !(1..=2).contains(&channels) || self.rate == 0 {
            return Err(bad("no channels or rate"));
        }
        let packed = BASE64_STANDARD
            .decode(&self.data)
            .map_err(|_| bad("not base64"))?;
        let bytes = decompress_to_vec_with_limit(&packed, MAX_SAMPLES * channels * 2)
            .map_err(|_| bad("cannot unpack it"))?;
        if bytes.is_empty() || bytes.len() % (channels * 2) != 0 {
            return Err(bad("not a whole number of samples"));
        }
        let channel = |n: usize| {
            bytes
                .chunks_exact(channels * 2)
                .map(|frame| {
                    let value = i16::from_le_bytes([frame[n * 2], frame[n * 2 + 1]]);
                    f32::from(value) / 32_767.0
                })
                .collect()
        };
        Ok(Box::new(Sample {
            rate: self.rate as f32,
            left: channel(0),
            right: channel(channels - 1),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_comes_back_as_it_was() {
        let (left, right) = ([0.0, 0.5, -0.25], [0.25, -0.5, 1.0]);
        let stored = UserSample::from_channels("two", 44_100, &left, &right).unwrap();
        let built = stored.build().unwrap();
        assert_eq!((stored.channels, built.rate), (2, 44_100.0));
        let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4);
        assert!(near(&built.left, &left) && near(&built.right, &right));
        let one = UserSample::from_channels("one", 44_100, &left, &left).unwrap();
        assert_eq!(one.channels, 1);
        assert_eq!(one.build().unwrap().right.len(), 3);
    }

    #[test]
    fn damage_is_an_error() {
        assert!(UserSample::from_channels("none", 44_100, &[], &[]).is_err());
        let good = UserSample::from_channels("x", 44_100, &[0.5; 8], &[0.5; 8]).unwrap();
        for bad in [
            UserSample {
                data: "?".into(),
                ..good.clone()
            },
            UserSample {
                channels: 0,
                ..good.clone()
            },
            UserSample { rate: 0, ..good },
        ] {
            assert!(bad.build().is_err());
        }
    }
}
