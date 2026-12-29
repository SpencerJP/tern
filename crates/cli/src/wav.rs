//! Just enough of the WAV format: writes stereo 32-bit float, reads PCM and float.

pub struct Audio {
    pub rate: u32,
    pub left: Vec<f32>,
    /// The same as `left` for a mono file.
    pub right: Vec<f32>,
}

impl Audio {
    pub fn measure(&self) -> tern_measure::Report {
        tern_measure::analyze(&self.left, &self.right, self.rate)
    }
}

pub fn encode(audio: &Audio) -> Vec<u8> {
    let data = audio.left.len() * 8;
    let mut out = Vec::with_capacity(44 + data);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes()); // float
    out.extend_from_slice(&2u16.to_le_bytes()); // channels
    out.extend_from_slice(&audio.rate.to_le_bytes());
    out.extend_from_slice(&(audio.rate * 8).to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes()); // bytes per frame
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data as u32).to_le_bytes());
    for (l, r) in audio.left.iter().zip(&audio.right) {
        out.extend_from_slice(&l.to_le_bytes());
        out.extend_from_slice(&r.to_le_bytes());
    }
    out
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Malformed files give an error, never a panic.
pub fn decode(bytes: &[u8]) -> Result<Audio, String> {
    let not_wav = || "not a WAV file".to_owned();
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err(not_wav());
    }
    let (mut format, mut data) = (None, None);
    let mut at = 12;
    while let (Some(id), Some(size)) = (bytes.get(at..at + 4), u32_at(bytes, at + 4)) {
        let start = at + 8;
        let end = start.saturating_add(size as usize).min(bytes.len());
        match id {
            b"fmt " => format = Some(&bytes[start..end]),
            b"data" => data = Some(&bytes[start..end]),
            _ => {}
        }
        // Chunks start on even offsets.
        at = start.saturating_add(size as usize + size as usize % 2);
    }
    let (format, data) = format.zip(data).ok_or_else(not_wav)?;
    let mut kind = u16_at(format, 0).ok_or_else(not_wav)?;
    let channels = usize::from(u16_at(format, 2).ok_or_else(not_wav)?);
    let rate = u32_at(format, 4).ok_or_else(not_wav)?;
    let bits = u16_at(format, 14).ok_or_else(not_wav)?;
    if kind == 0xFFFE {
        kind = u16_at(format, 24).ok_or_else(not_wav)?;
    }
    let read: fn(&[u8]) -> f32 = match (kind, bits) {
        (1, 16) => |b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0,
        (1, 24) => |b| i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2_147_483_648.0,
        (1, 32) => |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
        (3, 32) => |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        _ => return Err(format!("unsupported WAV: format {kind}, {bits} bits")),
    };
    if channels == 0 || rate == 0 {
        return Err(not_wav());
    }
    let size = usize::from(bits / 8);
    let frames = data.chunks_exact(size * channels);
    let channel = |n: usize| {
        frames
            .clone()
            .map(|frame| {
                let value = read(&frame[n * size..(n + 1) * size]);
                if value.is_finite() { value } else { 0.0 }
            })
            .collect::<Vec<_>>()
    };
    Ok(Audio {
        rate,
        left: channel(0),
        right: channel(usize::from(channels > 1)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_can_be_read() {
        let audio = Audio {
            rate: 44_100,
            left: vec![0.0, 0.5, -1.0],
            right: vec![0.25, -0.5, 1.0],
        };
        let read = decode(&encode(&audio)).unwrap();
        assert_eq!(read.rate, 44_100);
        assert_eq!((read.left, read.right), (audio.left, audio.right));
    }

    #[test]
    fn broken_files_are_errors_not_crashes() {
        let whole = encode(&Audio {
            rate: 48_000,
            left: vec![0.0; 4],
            right: vec![0.0; 4],
        });
        for length in 0..whole.len() {
            let _ = decode(&whole[..length]);
        }
        assert!(decode(b"RIFF\0\0\0\0WAVEfmt \xff\xff\xff\xff").is_err());
    }
}
