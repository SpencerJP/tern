//! The pads of a drum track. A note plays the pad that has its number.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::document::{LOUDEST, QUIETEST};

pub const LOWEST_PAD: u8 = 36;
pub const HIGHEST_PAD: u8 = 99;
/// Groups are numbered from 1. A pad in group 0 is in none.
pub const MOST_CHOKES: u8 = 8;
/// The furthest a pad or a note is tuned either way, in semitones.
pub const MOST_TUNE: i8 = 24;
pub const SHORTEST_DECAY: f32 = 0.02;
/// Seconds. A sample with this decay is left as it is.
pub const LONGEST_DECAY: f32 = 4.0;
pub const DARKEST: f32 = 200.0;
/// A filter this high is no filter.
pub const BRIGHTEST: f32 = 20_000.0;
const LATEST_START: f32 = 0.9;
const LONGEST_NAME: usize = crate::edit::LONGEST_NAME;

fn zero<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// One sound of a drum track, and its part in the track's mix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Pad {
    /// The note that plays it, from `LOWEST_PAD` to `HIGHEST_PAD`. No two have one.
    pub note: u8,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "zero")]
    pub gain_db: f32,
    #[serde(default, skip_serializing_if = "zero")]
    pub pan: f32,
    #[serde(default, skip_serializing_if = "zero")]
    pub mute: bool,
    #[serde(default, skip_serializing_if = "zero")]
    pub solo: bool,
    /// A hit cuts off whatever else in its group is sounding.
    #[serde(default, skip_serializing_if = "zero")]
    pub choke: u8,
    pub source: PadSource,
}

/// Where a pad's sound comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PadSource {
    /// A recorded sound.
    Sample {
        /// Which of them.
        sound: String,
        /// Semitones.
        #[serde(default)]
        tune: i8,
        /// How far into it a hit begins, 0 to 0.9.
        #[serde(default)]
        start: f32,
        /// Seconds.
        #[serde(default = "longest_decay")]
        decay: f32,
        /// Hz, of a low-pass filter.
        #[serde(default = "brightest")]
        tone: f32,
        /// 0 to 1.
        #[serde(default)]
        drive: f32,
    },
    /// A synth of its own.
    Tern {
        patch: String,
        /// What that patch is called, as for a track.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        preset: String,
        /// The note that it plays.
        note: u8,
        #[serde(default)]
        tune: i8,
    },
    /// From a later version. Silent, and saved again as it was.
    #[serde(untagged)]
    #[ts(skip)]
    Unknown(Value),
}

fn longest_decay() -> f32 {
    LONGEST_DECAY
}

fn brightest() -> f32 {
    BRIGHTEST
}

impl Pad {
    /// One as loud as it comes, in the middle and in no group.
    pub fn new(note: u8, name: &str, source: PadSource) -> Self {
        Self {
            note,
            name: name.into(),
            gain_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            choke: 0,
            source,
        }
    }

    /// The one for a note of a General MIDI drum part, or for the nearest sound there is.
    pub fn general(note: u8) -> Self {
        let (name, sound, choke) = match note {
            36 => ("Kick", "kick-deep", 0),
            38 | 40 => ("Snare", "snare", 0),
            39 => ("Clap", "clap", 0),
            41 | 43 | 45 => ("Low tom", "tom-low", 0),
            47 | 48 | 50 => ("High tom", "tom-high", 0),
            42 | 44 => ("Hat", "hat-closed", 1),
            46 => ("Open hat", "hat-open", 1),
            49 | 57 => ("Crash", "crash", 0),
            56 => ("Cowbell", "cowbell", 0),
            70 | 82 => ("Shaker", "shaker", 0),
            _ => ("Rim", "rim", 0),
        };
        let source = PadSource::Sample {
            sound: sound.into(),
            tune: 0,
            start: 0.0,
            decay: LONGEST_DECAY,
            tone: BRIGHTEST,
            drive: 0.0,
        };
        Self {
            choke,
            ..Self::new(note, name, source)
        }
    }
}

fn short(name: &mut String) {
    if let Some((end, _)) = name.char_indices().nth(LONGEST_NAME) {
        name.truncate(end);
    }
}

/// `value` within the limits, or `usual` if it is not a number.
fn limit(value: &mut f32, low: f32, high: f32, usual: f32) {
    *value = if value.is_nan() {
        usual
    } else {
        value.clamp(low, high)
    };
}

/// Puts pads in order and their values within limits, and refuses what cannot be put right.
pub(crate) fn settle_pads(pads: &mut [Pad]) -> Result<(), String> {
    // Their order is the song's own, so two on one note may be anywhere in it.
    let mut notes: Vec<u8> = pads.iter().map(|p| p.note).collect();
    notes.sort_unstable();
    if notes.windows(2).any(|w| w[0] == w[1]) {
        return Err("two pads have one note".into());
    }
    for pad in pads {
        if !(LOWEST_PAD..=HIGHEST_PAD).contains(&pad.note) {
            return Err(format!("there is no pad for note {}", pad.note));
        }
        short(&mut pad.name);
        limit(&mut pad.gain_db, QUIETEST, LOUDEST, 0.0);
        limit(&mut pad.pan, -1.0, 1.0, 0.0);
        pad.choke = pad.choke.min(MOST_CHOKES);
        match &mut pad.source {
            PadSource::Sample {
                tune,
                start,
                decay,
                tone,
                drive,
                ..
            } => {
                *tune = (*tune).clamp(-MOST_TUNE, MOST_TUNE);
                limit(start, 0.0, LATEST_START, 0.0);
                limit(decay, SHORTEST_DECAY, LONGEST_DECAY, LONGEST_DECAY);
                limit(tone, DARKEST, BRIGHTEST, BRIGHTEST);
                limit(drive, 0.0, 1.0, 0.0);
            }
            PadSource::Tern {
                preset, note, tune, ..
            } => {
                if *note > 127 {
                    return Err("that is not a note".into());
                }
                *tune = (*tune).clamp(-MOST_TUNE, MOST_TUNE);
                short(preset);
            }
            PadSource::Unknown(_) => {}
        }
    }
    Ok(())
}
