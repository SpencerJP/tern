//! Turns a song into a WAV file, faster than it plays, with the player that plays it. A page does
//! this on a worker, with its own copy of this module: JavaScript writes a song file into
//! `bounce_input`, calls `bounce_start`, and then `bounce_step` until it gives nothing more.

use std::cell::RefCell;

use tern_measure::{Meter, MixReport};
use tern_song::{Clip, File, TICKS, Target, TempoMap};

use crate::{
    Player, load,
    recording::{PIECE, pack},
};

/// The longest the last note may ring on after the song.
const LONGEST_TAIL_SECONDS: f32 = 30.0;
/// Quieter than this is silence: -100 dB.
const SILENT: f32 = 0.00001;
/// Frames to a block. The sound is the same to the last bit for one length of block only, so every
/// file is made with this one.
pub const BLOCK: usize = 512;
/// Bars that are measured each by itself.
const MOST_BARS: u32 = 10_000;
/// Longest input, as for `studio_input`.
const LONGEST: usize = 1 << 26;

/// The whole song once, whatever its loop, and then what still rings.
pub struct Bounce {
    player: Player,
    /// What will not sound as it should.
    pub warnings: Vec<String>,
    /// Frames made, those in the song itself, and the most there can be.
    done: usize,
    length: usize,
    longest: usize,
    /// Silence after the song, left out unless something is heard after it.
    held: Vec<f32>,
    /// The loudest it has been.
    pub peak: f32,
    tempo: TempoMap,
    /// The frame that each bar of the song ends at.
    bars: Vec<usize>,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Bounce {
    /// `file` must be settled, as it is when read by `File::parse`.
    pub fn new(file: &File, rate: f32) -> Self {
        let mut loaded = load(file, rate);
        loaded.player.set_cycle(None);
        loaded.player.play();
        let clips = file.song.tracks.iter().flat_map(|t| &t.clips);
        let last = clips.map(Clip::end).max().unwrap_or(0);
        let tempo = TempoMap::new(&file.song.tempo);
        let frame = |tick| tempo.sample(tick, rate.into()) as usize;
        let meter = file.song.meter.first();
        let bar = meter
            .map_or(4 * TICKS, |m| m.beats * 4 * TICKS / m.unit)
            .max(1);
        let bars = (1..=last.div_ceil(bar).min(MOST_BARS)).map(|n| frame(n.saturating_mul(bar)));
        let (length, bars) = (frame(last), bars.collect());
        Self {
            player: loaded.player,
            warnings: loaded.warnings,
            done: 0,
            length,
            longest: length + (LONGEST_TAIL_SECONDS * rate) as usize,
            held: Vec::new(),
            peak: 0.0,
            tempo,
            bars,
            left: Vec::new(),
            right: Vec::new(),
        }
    }

    /// One track by itself, whether it is muted or not.
    pub fn alone(mut file: File, rate: f32) -> Self {
        for track in &mut file.song.tracks {
            (track.mute, track.solo) = (false, false);
        }
        Self::new(&file, rate)
    }

    /// One track by itself as a recording has it: before its volume and pan.
    pub fn stem(mut file: File, rate: f32) -> Self {
        for track in &mut file.song.tracks {
            (track.gain_db, track.pan) = (0.0, 0.0);
            (track.mute, track.solo) = (false, false);
            track
                .lanes
                .retain(|l| !matches!(l.target, Target::Volume | Target::Pan));
        }
        Self::new(&file, rate)
    }

    /// Adds the next `block` frames or fewer to `out`, left and right by turns. False once there
    /// are no more.
    pub fn step(&mut self, block: usize, out: &mut Vec<f32>) -> bool {
        if self.done >= self.longest || (self.done >= self.length && self.player.asleep()) {
            return false;
        }
        let frames = block.max(1).min(self.longest - self.done);
        self.left.resize(frames, 0.0);
        self.right.resize(frames, 0.0);
        self.player.render(&mut self.left, &mut self.right);
        for (at, (l, r)) in (self.done..).zip(self.left.iter().zip(&self.right)) {
            let loud = l.abs().max(r.abs());
            self.peak = self.peak.max(loud);
            self.held.extend([l, r]);
            // The effects are given longer to finish than most need.
            if at < self.length || loud > SILENT {
                out.append(&mut self.held);
            }
        }
        self.done += frames;
        true
    }

    /// To measure what `step` makes, with each bar as a part.
    pub fn meter(&self, rate: f32) -> Meter {
        Meter::new(rate.into(), self.bars.clone())
    }

    /// Has the clicks in beats, as everything else in a song is.
    pub fn in_beats(&self, mut report: MixReport, rate: f32) -> MixReport {
        let rate = f64::from(rate);
        for at in &mut report.clicks {
            *at = self.tempo.moment((*at * rate) as u64, rate).beats;
        }
        report
    }

    /// How much of the song is done, up to 1.
    pub fn progress(&self) -> f64 {
        (self.done as f64 / self.length.max(1) as f64).min(1.0)
    }
}

/// The start of a WAV file of 32-bit floats, for this many frames on two channels. None if they are
/// too many for one.
pub fn wav_header(frames: usize, rate: u32) -> Option<Vec<u8>> {
    let bytes = u32::try_from(frames.checked_mul(8)?).ok()?;
    let mut out = Vec::with_capacity(44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&bytes.checked_add(36)?.to_le_bytes());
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
    Some(out)
}

#[derive(Default)]
struct Worker {
    input: Vec<u8>,
    bounce: Option<Bounce>,
    rate: u32,
    samples: Vec<f32>,
    text: Vec<u8>,
    meter: Option<Meter>,
    /// Pieces of a recording, as `pack` writes them.
    packed: Vec<u8>,
}

thread_local! {
    static WORKER: RefCell<Worker> = RefCell::default();
}

fn with<T>(act: impl FnOnce(&mut Worker) -> T) -> T {
    WORKER.with_borrow_mut(act)
}

/// Makes room for a song file with its patches, and says where to write it.
#[unsafe(no_mangle)]
pub extern "C" fn bounce_input(len: usize) -> *mut u8 {
    with(|worker| {
        worker.input.clear();
        worker.input.resize(len.min(LONGEST), 0);
        worker.input.as_mut_ptr()
    })
}

/// Opens the song in the input. False if it cannot be read. Either way `bounce_text` says why, or
/// what will not sound as it should.
#[unsafe(no_mangle)]
pub extern "C" fn bounce_start(rate: u32) -> bool {
    start(rate as f32, |file, rate| Bounce::new(&file, rate))
}

/// As `bounce_start`, for a song of one track that is to be heard even if it is muted.
#[unsafe(no_mangle)]
pub extern "C" fn bounce_alone(rate: u32) -> bool {
    start(rate as f32, Bounce::alone)
}

/// As `bounce_start`, for a song of one track that is to be frozen. Then come `bounce_pack`s.
#[unsafe(no_mangle)]
pub extern "C" fn bounce_stem(rate: f32) -> bool {
    start(rate, Bounce::stem)
}

fn start(rate: f32, open: impl FnOnce(File, f32) -> Bounce) -> bool {
    with(|worker| {
        let text = String::from_utf8_lossy(&std::mem::take(&mut worker.input)).into_owned();
        // A browser can have a rate that is not a whole number, though none is known to.
        let rate = rate.clamp(8_000.0, 192_000.0);
        worker.rate = rate as u32;
        worker.samples.clear();
        let (says, opened) = match File::parse(&text) {
            Ok((file, mut warnings)) => {
                let bounce = open(file, rate);
                warnings.extend_from_slice(&bounce.warnings);
                worker.meter = Some(bounce.meter(rate));
                worker.bounce = Some(bounce);
                (warnings.join("\n"), true)
            }
            Err(error) => (error, false),
        };
        worker.text = says.into_bytes();
        opened
    })
}

/// Makes about a second of sound. Returns how many floats are at `bounce_samples`, left and right by
/// turns, which can be none before the end. See `bounce_progress`.
#[unsafe(no_mangle)]
pub extern "C" fn bounce_step() -> usize {
    with(|worker| {
        worker.samples.clear();
        let blocks = worker.rate as usize / BLOCK;
        let Some(bounce) = &mut worker.bounce else {
            return 0;
        };
        let mut more = true;
        for _ in 0..blocks {
            more = more && bounce.step(BLOCK, &mut worker.samples);
        }
        if !more {
            worker.bounce = None;
        }
        worker.samples.len()
    })
}

/// Makes about a second of sound and measures it. Once there is no more, returns the length of the
/// report in `bounce_text`, which is a `MixReport` with the clicks in beats, and until then 0.
#[unsafe(no_mangle)]
pub extern "C" fn bounce_measure() -> usize {
    with(|worker| {
        let (Some(bounce), Some(meter)) = (&mut worker.bounce, &mut worker.meter) else {
            return 0;
        };
        for _ in 0..worker.rate as usize / BLOCK {
            let more = bounce.step(BLOCK, &mut worker.samples);
            meter.push(&worker.samples);
            worker.samples.clear();
            if !more {
                let (bounce, meter) = (worker.bounce.take(), worker.meter.take());
                let (Some(bounce), Some(meter)) = (bounce, meter) else {
                    return 0;
                };
                let report = bounce.in_beats(meter.finish(), worker.rate as f32);
                worker.text = serde_json::to_vec(&report).unwrap_or_default();
                return worker.text.len();
            }
        }
        0
    })
}

/// Makes a third of a second or so of a recording. Returns how many bytes of it are at `bounce_packed`, for
/// `studio_record`. See `bounce_progress`.
#[unsafe(no_mangle)]
pub extern "C" fn bounce_pack() -> usize {
    with(|worker| {
        worker.packed.clear();
        let Some(bounce) = &mut worker.bounce else {
            return 0;
        };
        let more = (0..PIECE * 2 / BLOCK).all(|_| bounce.step(BLOCK, &mut worker.samples));
        // What is left over waits for the next call, or for ever if there is none.
        let whole = worker.samples.len() / (PIECE * 2) * PIECE * 2;
        let ready = if more { whole } else { worker.samples.len() };
        for piece in worker.samples[..ready].chunks(PIECE * 2) {
            pack(piece, &mut worker.packed);
        }
        worker.samples.drain(..ready);
        if !more {
            worker.bounce = None;
        }
        worker.packed.len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bounce_packed() -> *const u8 {
    with(|worker| worker.packed.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn bounce_samples() -> *const f32 {
    with(|worker| worker.samples.as_ptr())
}

/// How much of the song is done, from 0 to 1, or -1 once there is no more to come.
#[unsafe(no_mangle)]
pub extern "C" fn bounce_progress() -> f64 {
    with(|worker| worker.bounce.as_ref().map_or(-1.0, Bounce::progress))
}

/// Puts the start of a file of this many frames in `bounce_text`. Returns its length, or 0 if they
/// are too many for a WAV file.
#[unsafe(no_mangle)]
pub extern "C" fn bounce_header(frames: f64) -> usize {
    with(|worker| {
        worker.text = wav_header(frames as usize, worker.rate).unwrap_or_default();
        worker.text.len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bounce_text() -> *const u8 {
    with(|worker| worker.text.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn bounce_text_length() -> usize {
    with(|worker| worker.text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONG: &str = r#"{"song":{"format":1,"tempo":[{"at":0,"bpm":120}],
        "loop":{"start":0,"end":960,"on":true},"tracks":[{"id":1,"instrument":
        {"kind":"tern","patch":"factory/Rubber Band"},"clips":[{"id":2,"at":0,"length":3840,"content":
        {"kind":"notes","loop":1920,"notes":[{"id":3,"at":100,"length":400,"note":50,"velocity":1}]
        }}]}]}}"#;

    #[test]
    fn the_worker_makes_what_the_command_line_does() {
        let (file, _) = File::parse(SONG).unwrap();
        let ([left, right], _) = crate::render(&file, 44_100.0, BLOCK);
        bounce_input(SONG.len());
        with(|w| w.input.copy_from_slice(SONG.as_bytes()));
        assert!(bounce_start(44_100));
        let mut all = Vec::new();
        let mut last = 0.0;
        while bounce_progress() >= 0.0 {
            assert!(bounce_progress() >= last);
            last = bounce_progress();
            bounce_step();
            with(|w| all.extend_from_slice(&w.samples));
        }
        assert_eq!(last, 1.0);
        let expected: Vec<f32> = left
            .iter()
            .zip(&right)
            .flat_map(|(l, r)| [*l, *r])
            .collect();
        assert!(all == expected);
        // The song is two seconds, whatever its loop, and then it rings.
        assert!(left.len() >= 88_200, "{}", left.len());
        assert_eq!((bounce_step(), bounce_header(left.len() as f64)), (0, 44));
        assert_eq!(bounce_header(1e9), 0);

        // Measured, it is the same sound.
        bounce_input(SONG.len());
        with(|w| w.input.copy_from_slice(SONG.as_bytes()));
        assert!(bounce_start(44_100));
        while bounce_measure() == 0 {}
        let report: serde_json::Value = with(|w| serde_json::from_slice(&w.text).unwrap());
        let seconds = left.len() as f64 / 44_100.0;
        assert_eq!(report["seconds"].as_f64(), Some(seconds));
        let peak = all.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let db = 20.0 * f64::from(peak).log10();
        assert!((report["peakDb"].as_f64().unwrap() - db).abs() < 1e-6);
        assert_eq!(report["partsDb"].as_array().unwrap().len(), 1);
        assert!(report["loudness"].is_f64());
        assert_eq!((bounce_measure(), bounce_step()), (0, 0));

        bounce_input(3);
        assert!(!bounce_start(48_000));
        assert!(with(|w| w.text.starts_with(b"not a song file")));
    }
}
