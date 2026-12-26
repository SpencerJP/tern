//! What a song is, and how it is read and written.
//!
//! Times are whole ticks, `TICKS` to a quarter note, so nothing drifts. Everything has an ID that is
//! never used again, and is named by it, never by its place in a list.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// Ticks in a quarter note. It divides evenly into triplets and 128th notes.
pub const TICKS: u32 = 960;
/// The version this code writes. A later one is refused, as saving it again would lose whatever
/// this code does not know of.
pub const FORMAT: u32 = 1;
/// The latest a song can reach: more than a day at 120 beats a minute.
pub const LONGEST: u32 = 1 << 28;
/// The shortest loop, a 128th note. Shorter ones would only buzz.
pub const SHORTEST_LOOP: u32 = TICKS / 32;
pub const SLOWEST: f64 = 20.0;
pub const FASTEST: f64 = 999.0;
/// The range of a track's volume, in dB.
pub const QUIETEST: f32 = -70.0;
pub const LOUDEST: f32 = 12.0;
pub(crate) const MOST_TRACKS: usize = 256;
/// How long the clip of a new track is: four bars.
const FIRST_CLIP: u32 = 4 * 4 * TICKS;

pub type Id = u32;

/// A song and the patches it uses, as one file. In the app the two are kept apart, because patches
/// can be megabytes and moving a note must not write them again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct File {
    pub song: Song,
    /// The text of patch files, by the keys the song's instruments use.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub patches: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub format: u32,
    /// Higher than every ID in use.
    #[serde(default)]
    pub next_id: Id,
    /// By time. One entry, at 0, until tempo changes are supported.
    pub tempo: Vec<Tempo>,
    #[serde(default = "four_four")]
    pub meter: Vec<Meter>,
    #[serde(default, rename = "loop", skip_serializing_if = "Option::is_none")]
    pub cycle: Option<Cycle>,
    #[serde(default)]
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tempo {
    pub at: u32,
    /// Quarter notes a minute.
    pub bpm: f64,
}

/// Beats in a bar, and which note is a beat: 6 and 8 for 6/8.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Meter {
    pub at: u32,
    pub beats: u32,
    pub unit: u32,
}

/// The part that playback repeats, if it is on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Cycle {
    pub start: u32,
    pub end: u32,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: Id,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub gain_db: f32,
    /// -1 is left, 1 is right.
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    pub instrument: Instrument,
    /// By time, never overlapping.
    #[serde(default)]
    pub clips: Vec<Clip>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Instrument {
    /// The synth, with the patch that has this key.
    Tern { patch: String },
    /// From a later version. Silent, and saved again as it was.
    #[serde(untagged)]
    Unknown(Value),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: Id,
    pub at: u32,
    pub length: u32,
    pub content: Content,
}

impl Clip {
    pub fn end(&self) -> u32 {
        self.at.saturating_add(self.length)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Content {
    Notes(Pattern),
    /// As for instruments.
    #[serde(untagged)]
    Unknown(Value),
}

/// Notes that repeat for as long as their clip lasts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    /// How much of it repeats, from its start.
    #[serde(rename = "loop")]
    pub cycle: u32,
    /// Where in that the clip begins.
    #[serde(default)]
    pub offset: u32,
    /// By time. Two of one pitch never overlap.
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct Note {
    pub id: Id,
    /// From the pattern's start.
    pub at: u32,
    pub length: u32,
    /// As in MIDI: 60 is middle C.
    pub note: u8,
    /// Above 0, up to 1.
    pub velocity: f32,
}

impl Note {
    pub fn end(&self) -> u32 {
        self.at.saturating_add(self.length)
    }
}

fn four_four() -> Vec<Meter> {
    vec![Meter {
        at: 0,
        beats: 4,
        unit: 4,
    }]
}

impl File {
    /// Reads a file from anywhere. It never panics, and what it returns keeps every rule above.
    /// Also returns a warning for each thing that will not be heard.
    pub fn parse(text: &str) -> Result<(Self, Vec<String>), String> {
        let mut file: Self =
            serde_json::from_str(text).map_err(|e| format!("not a song file: {e}"))?;
        let warnings = file.song.settle()?;
        Ok((file, warnings))
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

impl Song {
    /// A new song: one track with an empty clip of four bars, which repeats.
    pub fn start() -> Self {
        Self {
            format: FORMAT,
            next_id: 3,
            tempo: vec![Tempo { at: 0, bpm: 120.0 }],
            meter: four_four(),
            cycle: Some(Cycle {
                start: 0,
                end: FIRST_CLIP,
                on: true,
            }),
            tracks: vec![Track::new(1, 2, "Track 1".into())],
        }
    }

    /// Puts right what can be, and refuses the rest.
    pub fn settle(&mut self) -> Result<Vec<String>, String> {
        if self.format == 0 {
            return Err("not a song: format must be 1 or higher".into());
        }
        if self.format > FORMAT {
            return Err(format!(
                "made by a newer version of Tern (format {})",
                self.format
            ));
        }
        let [tempo] = &mut self.tempo[..] else {
            return Err("a song must have one tempo".into());
        };
        let [meter] = &self.meter[..] else {
            return Err("a song must have one time signature".into());
        };
        if tempo.at != 0 || meter.at != 0 {
            return Err("the tempo and time signature must start at 0".into());
        }
        if !tempo.bpm.is_finite() {
            return Err("the tempo is not a number".into());
        }
        tempo.bpm = tempo.bpm.clamp(SLOWEST, FASTEST);
        if !(1..=32).contains(&meter.beats) || ![1, 2, 4, 8, 16, 32].contains(&meter.unit) {
            return Err(format!(
                "{}/{} is not a time signature",
                meter.beats, meter.unit
            ));
        }
        if let Some(cycle) = &self.cycle
            && (cycle.end > LONGEST || cycle.end.saturating_sub(cycle.start) < SHORTEST_LOOP)
        {
            return Err("the loop must end after it starts".into());
        }
        if self.tracks.len() > MOST_TRACKS {
            return Err(format!("more than {MOST_TRACKS} tracks"));
        }

        let mut warnings = Vec::new();
        let mut ids = Ids::default();
        for track in &mut self.tracks {
            track.settle(&mut ids, &mut warnings)?;
        }
        self.next_id = self.next_id.max(ids.highest.saturating_add(1));
        Ok(warnings)
    }
}

#[derive(Default)]
struct Ids {
    used: HashSet<Id>,
    highest: Id,
}

impl Ids {
    fn add(&mut self, id: Id) -> Result<(), String> {
        // The last one is left, so that there is always a next.
        if id == Id::MAX || !self.used.insert(id) {
            return Err(format!("the ID {id} is used twice or too high"));
        }
        self.highest = self.highest.max(id);
        Ok(())
    }
}

/// Of something this version should know, and yet could not read.
fn unknown(value: &Value, known: &str, what: &str) -> Result<String, String> {
    match value["kind"].as_str() {
        Some(kind) if kind != known => Ok(format!(
            "{what} \"{kind}\" needs a newer version of Tern and is silent"
        )),
        _ => Err(format!("a damaged {what}")),
    }
}

impl Track {
    /// One with an empty clip of four bars.
    pub(crate) fn new(id: Id, clip: Id, name: String) -> Self {
        let clip = Clip {
            id: clip,
            at: 0,
            length: FIRST_CLIP,
            content: Content::Notes(Pattern {
                cycle: FIRST_CLIP,
                offset: 0,
                notes: Vec::new(),
            }),
        };
        Self {
            id,
            name,
            gain_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            instrument: Instrument::Tern {
                patch: "factory/Rubber Band".into(),
            },
            clips: vec![clip],
        }
    }

    fn settle(&mut self, ids: &mut Ids, warnings: &mut Vec<String>) -> Result<(), String> {
        ids.add(self.id)?;
        let limit = |value: f32, low: f32, high: f32| {
            if value.is_nan() {
                0.0
            } else {
                value.clamp(low, high)
            }
        };
        self.gain_db = limit(self.gain_db, QUIETEST, LOUDEST);
        self.pan = limit(self.pan, -1.0, 1.0);
        if let Instrument::Unknown(value) = &self.instrument {
            warnings.push(unknown(value, "tern", "instrument")?);
        }
        for clip in &mut self.clips {
            ids.add(clip.id)?;
            if clip.length == 0 || clip.end() > LONGEST {
                return Err(format!("clip {} is empty or too long", clip.id));
            }
            match &mut clip.content {
                Content::Notes(pattern) => {
                    pattern.check(ids)?;
                    pattern.settle();
                }
                Content::Unknown(value) => {
                    warnings.push(unknown(value, "notes", "clip")?);
                }
            }
        }
        // A clip gives way to the one that starts next.
        self.clips.sort_by_key(|c| (c.at, c.id));
        let starts: Vec<u32> = self.clips.iter().skip(1).map(|c| c.at).collect();
        for (clip, next) in self.clips.iter_mut().zip(starts) {
            clip.length = clip.length.min(next - clip.at);
        }
        self.clips.retain(|c| c.length > 0);
        Ok(())
    }
}

impl Pattern {
    fn check(&self, ids: &mut Ids) -> Result<(), String> {
        if !(SHORTEST_LOOP..=LONGEST).contains(&self.cycle) || self.offset >= self.cycle {
            return Err("a clip's loop is too short, or starts outside it".into());
        }
        for note in &self.notes {
            ids.add(note.id)?;
            let sound = note.velocity > 0.0 && note.velocity <= 1.0;
            if note.note > 127 || note.length == 0 || note.end() > LONGEST || !sound {
                return Err(format!("note {} is not a note", note.id));
            }
        }
        Ok(())
    }

    /// Sorts the notes, and ends each where the next of its pitch starts. The synth ends notes by
    /// pitch, so an overlap would end the wrong one.
    pub fn settle(&mut self) {
        self.notes.sort_by_key(|n| (n.at, n.note, n.id));
        let mut last: [Option<usize>; 128] = [None; 128];
        for i in 0..self.notes.len() {
            let Note { at, note, .. } = self.notes[i];
            let Some(last) = last.get_mut(usize::from(note)) else {
                continue;
            };
            if let Some(before) = last.replace(i) {
                let before = &mut self.notes[before];
                before.length = before.length.min(at - before.at);
            }
        }
        self.notes.retain(|n| n.length > 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONG: &str = r#"{"song":{"format":1,"next_id":9,"tempo":[{"at":0,"bpm":128.0}],
        "meter":[{"at":0,"beats":4,"unit":4}],"loop":{"start":0,"end":3840,"on":true},"tracks":[
        {"id":1,"name":"Bass","gain_db":-3.0,"pan":0.5,"mute":false,"solo":false,
         "instrument":{"kind":"tern","patch":"a"},"clips":[{"id":2,"at":0,"length":7680,
         "content":{"kind":"notes","loop":3840,"offset":0,"notes":[
         {"id":3,"at":0,"length":480,"note":36,"velocity":0.8},
         {"id":4,"at":960,"length":480,"note":38,"velocity":0.5}]}}]},
        {"id":5,"name":"Later","gain_db":0.0,"pan":0.0,"mute":false,"solo":false,
         "instrument":{"kind":"sampler","slices":[1,2]},"clips":[{"id":6,"at":0,"length":960,
         "content":{"kind":"audio","file":"x"}}]}]},"patches":{"a":{"format":1}}}"#;

    fn notes(list: &[(u32, u32, u8)]) -> Pattern {
        let notes = list.iter().zip(1..);
        let mut pattern = Pattern {
            cycle: 3840,
            offset: 0,
            notes: notes
                .map(|(&(at, length, note), id)| Note {
                    id,
                    at,
                    length,
                    note,
                    velocity: 1.0,
                })
                .collect(),
        };
        pattern.settle();
        pattern
    }

    #[test]
    fn a_file_comes_back_the_same_with_what_it_does_not_know() {
        let (file, warnings) = File::parse(SONG).unwrap();
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        let text = file.to_json();
        assert_eq!(File::parse(&text).unwrap().0, file);
        let same: Value = serde_json::from_str(SONG).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), same);
    }

    #[test]
    fn notes_of_one_pitch_never_overlap() {
        let fixed = notes(&[(480, 100, 60), (0, 960, 60), (0, 960, 64), (480, 50, 60)]);
        let found: Vec<_> = fixed
            .notes
            .iter()
            .map(|n| (n.at, n.length, n.note))
            .collect();
        assert_eq!(found, [(0, 480, 60), (0, 960, 64), (480, 50, 60)]);
    }

    #[test]
    fn a_clip_gives_way_to_the_next() {
        let text = SONG.replace(
            r#"{"id":6,"at":0"#,
            r#"{"id":7,"at":500,"length":10,"content":{"kind":"x"}},{"id":6,"at":0"#,
        );
        let (file, _) = File::parse(&text).unwrap();
        let clips = &file.song.tracks[1].clips;
        assert_eq!((clips[0].id, clips[0].length), (6, 500));
        assert_eq!((clips[1].id, clips[1].length), (7, 10));
    }

    #[test]
    fn a_wrong_file_is_refused() {
        for (from, to) in [
            (r#""format":1,"next"#, r#""format":0,"next"#),
            (r#""format":1,"next"#, r#""format":2,"next"#),
            (r#""bpm":128.0"#, r#""bpm":null"#),
            (r#"{"at":0,"bpm":128.0}"#, ""),
            (r#""unit":4"#, r#""unit":5"#),
            (r#""end":3840"#, r#""end":0"#),
            (r#""id":4"#, r#""id":3"#),
            (r#""id":4"#, r#""id":4294967295"#),
            (r#""note":36"#, r#""note":128"#),
            (r#""velocity":0.5"#, r#""velocity":0"#),
            (r#""length":7680"#, r#""length":4294967295"#),
            (r#""loop":3840"#, r#""loop":1"#),
            (r#""offset":0"#, r#""offset":3840"#),
            // Known, but damaged, which is not the same as unknown.
            (r#""patch":"a""#, r#""patch":3"#),
            (r#""kind":"notes""#, r#""kind":"notes","notes":3"#),
        ] {
            let text = SONG.replacen(from, to, 1);
            assert_ne!(text, SONG, "{from}");
            assert!(File::parse(&text).is_err(), "{from} to {to}");
        }
    }

    #[test]
    fn values_out_of_range_are_limited_and_the_next_id_is_free() {
        let text = SONG
            .replace("128.0", "5000")
            .replace("-3.0", "1e99")
            .replace(r#""next_id":9"#, r#""next_id":2"#);
        let (file, _) = File::parse(&text).unwrap();
        assert_eq!(file.song.tempo[0].bpm, FASTEST);
        assert_eq!(file.song.tracks[0].gain_db, LOUDEST);
        assert_eq!(file.song.next_id, 7);
    }

    #[test]
    fn damage_never_panics() {
        let mut state = 1u32;
        let mut dice = |n: usize| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as usize % n
        };
        let mut read = 0;
        for _ in 0..20_000 {
            let mut bytes = SONG.as_bytes().to_vec();
            for _ in 0..1 + dice(3) {
                let at = dice(bytes.len());
                bytes[at] = b"0123456789-e.,\"{}[]n"[dice(20)];
            }
            let text = String::from_utf8_lossy(&bytes);
            if let Ok((file, _)) = File::parse(&text) {
                read += 1;
                for track in &file.song.tracks {
                    crate::compile(track);
                }
            }
        }
        assert!(read > 100, "{read}");
    }
}
