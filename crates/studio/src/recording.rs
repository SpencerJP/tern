//! A track as sound that was made before, for one that is frozen. It is before the track's volume and
//! pan, which can still be moved.
//!
//! Samples have 16 bits, scaled to the loudest near them: a minute takes 11 MB at 48 kHz, and what
//! that loses is 96 dB below the sound itself. Silence takes nothing.

/// Frames that share a scale.
pub const PIECE: usize = 8192;

struct Piece {
    /// What a sample of 1 stands for, or 0 if all of it is silent.
    scale: f32,
    /// Left and right by turns.
    samples: Box<[i16]>,
}

/// From the first sample of the song on.
#[derive(Default)]
pub struct Recording {
    pieces: Vec<Piece>,
}

/// Writes up to a piece of sound, left and right by turns, as `Recording::take` reads it: its
/// scale, how many samples follow, and those.
pub fn pack(sound: &[f32], out: &mut Vec<u8>) {
    let loudest = sound.iter().fold(0.0f32, |most, s| most.max(s.abs()));
    let scale = loudest / f32::from(i16::MAX);
    let silent = scale == 0.0 || !scale.is_finite();
    let samples = if silent { &[][..] } else { sound };
    out.extend_from_slice(&(if silent { 0.0 } else { scale }).to_le_bytes());
    out.extend_from_slice(&(samples.len() as u32).to_le_bytes());
    for sample in samples {
        // What is out of range or not a number comes out as the nearest there is.
        let whole = (sample / scale).round() as i16;
        out.extend_from_slice(&whole.to_le_bytes());
    }
}

impl Recording {
    /// Adds what `pack` wrote, any number of pieces but whole ones. Every piece but the last has to
    /// be full. False if it is something else. Allocates.
    pub fn take(&mut self, mut bytes: &[u8]) -> bool {
        while let Some((head, rest)) = bytes.split_first_chunk::<8>() {
            let [a, b, c, d, e, f, g, h] = *head;
            let scale = f32::from_le_bytes([a, b, c, d]);
            let count = u32::from_le_bytes([e, f, g, h]) as usize;
            if count > PIECE * 2 || !scale.is_finite() {
                return false;
            }
            let Some((samples, rest)) = rest.split_at_checked(count * 2) else {
                return false;
            };
            let samples = samples.as_chunks::<2>().0.iter();
            self.pieces.push(Piece {
                scale,
                samples: samples.map(|two| i16::from_le_bytes(*two)).collect(),
            });
            bytes = rest;
        }
        bytes.is_empty()
    }

    /// Adds the sound from a sample of the song on to what is there. After its end is silence.
    pub fn add(&self, at: u64, left: &mut [f32], right: &mut [f32]) {
        let mut at = usize::try_from(at).unwrap_or(usize::MAX);
        let mut out = left.iter_mut().zip(right);
        while let Some(piece) = self.pieces.get(at / PIECE) {
            let within = at % PIECE;
            let frames = piece.samples.as_chunks::<2>().0;
            let most = (PIECE - within).min(out.len());
            if most == 0 {
                return;
            }
            let frames = frames.get(within..).unwrap_or_default();
            // `frames` is second, or a pair of outputs would be lost where it ends.
            let mut wrote = 0;
            for (l, r) in out.by_ref().take(most.min(frames.len())) {
                if let Some([a, b]) = frames.get(wrote) {
                    *l += f32::from(*a) * piece.scale;
                    *r += f32::from(*b) * piece.scale;
                }
                wrote += 1;
            }
            // The rest of a silent piece.
            if wrote < most {
                out.nth(most - wrote - 1);
            }
            at += most;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_in_comes_out_from_any_place() {
        // Quiet in the first piece, silent in the second, loud in the third, which is cut short.
        let frames = PIECE * 2 + 1000;
        let sample = |i: usize| match i / PIECE {
            0 => (i as f32 * 0.1).sin() * 0.001,
            1 => 0.0,
            _ => (i as f32 * 0.1).cos() * 3.0,
        };
        let sound: Vec<f32> = (0..frames).flat_map(|i| [sample(i), -sample(i)]).collect();
        let mut bytes = Vec::new();
        sound.chunks(PIECE * 2).for_each(|p| pack(p, &mut bytes));
        assert!(bytes.len() < (PIECE + 1000) * 4 + 100);
        let mut recording = Recording::default();
        assert!(recording.take(&bytes));

        let (mut left, mut right) = (vec![1.0f32; frames + 500], vec![0.0f32; frames + 500]);
        let mut at = 0;
        for size in [1, 100, 8000, 128, 9000, 30_000] {
            let end = (at + size).min(left.len());
            recording.add(at as u64, &mut left[at..end], &mut right[at..end]);
            at = end;
        }
        assert_eq!(at, left.len());
        for i in 0..left.len() {
            let wanted = if i < frames { sample(i) } else { 0.0 };
            let near: f32 = if i < PIECE { 1e-7 } else { 1e-4 };
            assert!((left[i] - 1.0 - wanted).abs() < near.max(2e-7), "{i}");
            assert!((right[i] + wanted).abs() < near, "{i}");
        }
        recording.add(u64::MAX, &mut left, &mut right);
    }

    #[test]
    fn what_is_not_a_recording_is_refused() {
        let mut recording = Recording::default();
        assert!(recording.take(&[]));
        assert!(!recording.take(&[1, 2, 3]));
        assert!(!recording.take(&[0, 0, 0, 0, 255, 255, 255, 255, 1]));
        assert!(!recording.take(&[0, 0, 0, 0, 2, 0, 0, 0, 1]));
    }
}
