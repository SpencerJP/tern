//! `tern-studio`: plays a song into a WAV file, with no screen or sound card.

use std::{path::Path, process::ExitCode, time::Instant};

const USAGE: &str = "\
tern-studio render <song.json> -o <out.wav> [--rate <hz>]

An instrument's patch is a key from the file's \"patches\", or \"factory/<name>\" for a preset that
comes with Tern.";

/// Stereo, 32-bit float.
fn wav([left, right]: &[Vec<f32>; 2], rate: u32) -> Result<Vec<u8>, String> {
    let bytes = u32::try_from(left.len() * 8).ok();
    let bytes = bytes.filter(|b| *b < u32::MAX - 36);
    let bytes = bytes.ok_or("the song is too long for a WAV file")?;
    let mut out = Vec::with_capacity(44 + left.len() * 8);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    // Float, two channels.
    out.extend_from_slice(&3u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 8).to_le_bytes());
    // Bytes in a frame, and bits in a sample.
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for (l, r) in left.iter().zip(right) {
        out.extend_from_slice(&l.to_le_bytes());
        out.extend_from_slice(&r.to_le_bytes());
    }
    Ok(out)
}

fn render(song: &Path, out: &Path, rate: u32) -> Result<(), String> {
    let text = std::fs::read_to_string(song).map_err(|e| format!("{}: {e}", song.display()))?;
    let (file, mut warnings) = tern_song::File::parse(&text)?;
    let started = Instant::now();
    let (sound, more) = tern_studio::render(&file, rate as f32, 512);
    let took = started.elapsed().as_secs_f64();
    warnings.extend(more);
    let peak = sound.iter().flatten().fold(0.0f32, |m, s| m.max(s.abs()));
    if peak > 1.0 {
        warnings.push("louder than full scale, so it will distort when played".into());
    }
    warnings.iter().for_each(|w| eprintln!("warning: {w}"));
    std::fs::write(out, wav(&sound, rate)?).map_err(|e| format!("{}: {e}", out.display()))?;
    let seconds = sound[0].len() as f64 / f64::from(rate);
    println!(
        "{}: {seconds:.1} s, peak {:.1} dB, rendered in {took:.1} s ({:.1}% of real time)",
        out.display(),
        20.0 * peak.log10(),
        100.0 * took / seconds.max(0.001),
    );
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (song, out, rate) = match words[..] {
        ["render", song, "-o", out] => (song, out, Some(48_000)),
        ["render", song, "-o", out, "--rate", rate] => (song, out, rate.parse().ok()),
        _ => ("", "", None),
    };
    let Some(rate) = rate.filter(|r| (22_050..=192_000).contains(r)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match render(song.as_ref(), out.as_ref(), rate) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(1)
        }
    }
}
