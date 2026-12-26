//! `tern-studio`: plays a song into a WAV file, with no screen or sound card.

use std::{path::Path, process::ExitCode, time::Instant};

use tern_studio::bounce::{BLOCK, Bounce, wav_header};

const USAGE: &str = "\
tern-studio render <song.json> -o <out.wav> [--rate <hz>]

An instrument's patch is a key from the file's \"patches\", or \"factory/<name>\" for a preset that
comes with Tern.";

fn render(song: &Path, out: &Path, rate: u32) -> Result<(), String> {
    let text = std::fs::read_to_string(song).map_err(|e| format!("{}: {e}", song.display()))?;
    let (file, mut warnings) = tern_song::File::parse(&text)?;
    let started = Instant::now();
    let mut bounce = Bounce::new(&file, rate as f32);
    let mut sound = Vec::new();
    while bounce.step(BLOCK, &mut sound) {}
    let took = started.elapsed().as_secs_f64();
    warnings.append(&mut bounce.warnings);
    let peak = bounce.peak;
    if peak > 1.0 {
        warnings.push("louder than full scale, so it will distort when played".into());
    }
    warnings.iter().for_each(|w| eprintln!("warning: {w}"));
    let frames = sound.len() / 2;
    let mut wav = wav_header(frames, rate).ok_or("the song is too long for a WAV file")?;
    wav.extend(sound.iter().flat_map(|s| s.to_le_bytes()));
    std::fs::write(out, wav).map_err(|e| format!("{}: {e}", out.display()))?;
    let seconds = frames as f64 / f64::from(rate);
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
