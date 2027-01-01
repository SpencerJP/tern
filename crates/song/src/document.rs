//! What a song is, and how it is read and written.
//!
//! Times are whole ticks, `TICKS` to a quarter note, so nothing drifts. Everything has an ID that is
//! never used again, and is named by it, never by its place in a list.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::{
    effects::{Effect, settle_effects},
    pads::{MOST_TUNE, Pad, PadSource, settle_pads},
};

/// Ticks in a quarter note. It divides evenly into triplets and 128th notes.
pub const TICKS: u32 = 960;
/// The version this code writes. A later one is refused, as saving it again would lose whatever
/// this code does not know of. 2 added automation and tempo changes, 3 drums and 4 effects. All of
/// those before are still read.
pub const FORMAT: u32 = 4;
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
/// Far more than anyone would draw or a MIDI file has, so that undo stays small.
pub(crate) const MOST_TEMPOS: usize = 1000;
pub(crate) const MOST_POINTS: usize = 1 << 16;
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
    /// By time, the first at 0. Each holds until the next.
    pub tempo: Vec<Tempo>,
    #[serde(default = "four_four")]
    pub meter: Vec<Meter>,
    #[serde(default, rename = "loop", skip_serializing_if = "Option::is_none")]
    pub cycle: Option<Cycle>,
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// Those that the whole mix goes through. Kept for a version that plays them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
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

impl Meter {
    /// How long a bar is, in ticks.
    pub fn bar(&self) -> u32 {
        self.beats * 4 * TICKS / self.unit.max(1)
    }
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
    /// Empty until someone gives it one. See `Song::titles`.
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
    /// Whether to play it as a recording, for less work. It sounds the same.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub frozen: bool,
    pub instrument: Instrument,
    /// What its sound goes through before its volume, in this order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    /// By time, never overlapping.
    #[serde(default)]
    pub clips: Vec<Clip>,
    /// Automation. No two move the same thing, and none is empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lanes: Vec<Lane>,
}

/// How something changes along the song: in straight lines from point to point, and level before
/// the first and after the last.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub id: Id,
    pub target: Target,
    /// By time. Two at one time are a jump, and there are never more.
    pub points: Vec<Point>,
}

/// What a lane moves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Target {
    /// The track's, from `QUIETEST` to `LOUDEST` in even steps of dB.
    Volume,
    /// The track's, from left to right.
    Pan,
    /// One of the synth's, by its permanent ID.
    Param { param: String },
    /// One of a parameter of one of the track's effects, as the effect calls it. `on` is one too.
    Effect { effect: Id, param: String },
    /// As for instruments.
    #[serde(untagged)]
    #[ts(skip)]
    Unknown(Value),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct Point {
    pub at: u32,
    /// How far along the knob's travel, 0 to 1. Lines between points are straight there, as in
    /// Live, so a sweep of a filter sounds even.
    pub value: f32,
}

/// Puts points in order, and leaves the first and last of those at one time.
pub(crate) fn settle_points(points: &mut Vec<Point>) {
    points.sort_by_key(|p| p.at);
    let mut kept: Vec<Point> = Vec::with_capacity(points.len());
    for point in points.drain(..) {
        if let [.., a, b] = kept[..]
            && a.at == point.at
            && b.at == point.at
        {
            kept.pop();
        }
        kept.push(point);
    }
    // A jump to where it was is no jump.
    kept.dedup();
    *points = kept;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Instrument {
    /// The synth, with the patch that has this key.
    Tern {
        patch: String,
        /// What that patch is called, or was last, as the song does not have the patch itself.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        preset: String,
    },
    /// A drum machine: a sound for each of its pads.
    Drums { pads: Vec<Pad> },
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
    /// How late every other sixteenth is heard, as a percentage of the two: from `STRAIGHT`, which
    /// is on time, to `MOST_SWING`. The notes stay where they are drawn.
    #[serde(default = "straight", skip_serializing_if = "is_straight")]
    pub swing: u8,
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
    /// Semitones from its sound's own pitch, for a drum pad.
    #[serde(default, skip_serializing_if = "is_unshifted")]
    pub pitch: i8,
    /// How likely it is to be heard: above 0, up to 1.
    #[serde(default = "certain", skip_serializing_if = "is_certain")]
    pub chance: f32,
}

pub const STRAIGHT: u8 = 50;
pub const MOST_SWING: u8 = 75;

pub(crate) fn straight() -> u8 {
    STRAIGHT
}

pub(crate) fn is_straight(swing: &u8) -> bool {
    *swing == STRAIGHT
}

pub(crate) fn certain() -> f32 {
    1.0
}

pub(crate) fn is_certain(chance: &f32) -> bool {
    *chance == 1.0
}

pub(crate) fn is_unshifted(pitch: &i8) -> bool {
    *pitch == 0
}

impl Note {
    /// Whether everything but its time is as it must be.
    pub(crate) fn sounds(&self) -> bool {
        let part = |x: f32| x > 0.0 && x <= 1.0;
        self.note <= 127
            && part(self.velocity)
            && part(self.chance)
            && (-MOST_TUNE..=MOST_TUNE).contains(&self.pitch)
    }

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
            tracks: vec![Track::new(1, 2, String::new())],
            effects: Vec::new(),
        }
    }

    /// What to call each track: its name, or else its preset's, with a number if that is taken.
    /// The oldest goes without, so that a number does not change when tracks are moved.
    pub fn titles(&self) -> Vec<String> {
        let mut titles: Vec<_> = self.tracks.iter().map(|t| t.name.clone()).collect();
        let mut unnamed: Vec<_> = (0..titles.len())
            .filter(|&i| titles[i].is_empty())
            .collect();
        unnamed.sort_by_key(|&i| self.tracks[i].id);
        for i in unnamed {
            let title = self.tracks[i].title();
            let mut free = title.to_owned();
            let mut number = 2;
            while titles.contains(&free) {
                free = format!("{title} {number}");
                number += 1;
            }
            titles[i] = free;
        }
        titles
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
        self.format = FORMAT;
        if self.tempo.is_empty() || self.tempo.len() > MOST_TEMPOS {
            return Err("a song must have a tempo, and not too many".into());
        }
        // Of two at one time, the later one in the file.
        self.tempo.reverse();
        self.tempo.sort_by_key(|t| t.at);
        self.tempo.dedup_by_key(|t| t.at);
        let [meter] = &self.meter[..] else {
            return Err("a song must have one time signature".into());
        };
        if self.tempo[0].at != 0 || meter.at != 0 {
            return Err("the tempo and time signature must start at 0".into());
        }
        for tempo in &mut self.tempo {
            if !tempo.bpm.is_finite() || tempo.at > LONGEST {
                return Err("a tempo is not a number, or too late".into());
            }
            tempo.bpm = tempo.bpm.clamp(SLOWEST, FASTEST);
        }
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
        settle_effects(&mut self.effects, &mut warnings)?;
        for effect in &self.effects {
            ids.add(effect.id)?;
        }
        if !self.effects.is_empty() {
            warnings.push("effects on the whole mix need a newer version of Tern".into());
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
fn unknown(value: &Value, known: &[&str], what: &str, so: &str) -> Result<String, String> {
    match value["kind"].as_str() {
        Some(kind) if !known.contains(&kind) => Ok(format!(
            "{what} \"{kind}\" needs a newer version of Tern and {so}"
        )),
        _ => Err(format!("a damaged {what}")),
    }
}

impl Track {
    /// Its name or else its preset's, whatever the other tracks are called.
    pub fn title(&self) -> &str {
        if !self.name.is_empty() {
            return &self.name;
        }
        match &self.instrument {
            Instrument::Tern { preset, .. } if !preset.is_empty() => preset,
            Instrument::Tern { patch, .. } => patch.strip_prefix("factory/").unwrap_or("Track"),
            Instrument::Drums { .. } => "Drums",
            Instrument::Unknown(_) => "Track",
        }
    }

    /// One with an empty clip of four bars.
    pub(crate) fn new(id: Id, clip: Id, name: String) -> Self {
        let clip = Clip {
            id: clip,
            at: 0,
            length: FIRST_CLIP,
            content: Content::Notes(Pattern {
                cycle: FIRST_CLIP,
                offset: 0,
                swing: STRAIGHT,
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
            frozen: false,
            instrument: Instrument::Tern {
                patch: "factory/Rubber Band".into(),
                preset: "Rubber Band".into(),
            },
            effects: Vec::new(),
            clips: vec![clip],
            lanes: Vec::new(),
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
        match &mut self.instrument {
            Instrument::Tern { .. } => {}
            Instrument::Drums { pads } => {
                settle_pads(pads)?;
                for pad in pads {
                    if let PadSource::Unknown(value) = &pad.source {
                        let known = ["sample", "tern"];
                        warnings.push(unknown(value, &known, "drum sound", "is silent")?);
                    }
                }
            }
            Instrument::Unknown(value) => {
                let known = ["tern", "drums"];
                warnings.push(unknown(value, &known, "instrument", "is silent")?);
            }
        }
        settle_effects(&mut self.effects, warnings)?;
        for effect in &self.effects {
            ids.add(effect.id)?;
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
                    warnings.push(unknown(value, &["notes"], "clip", "is silent")?);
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

        for lane in &mut self.lanes {
            ids.add(lane.id)?;
            if let Target::Unknown(value) = &lane.target {
                let known = ["volume", "pan", "param", "effect"];
                warnings.push(unknown(value, &known, "automation", "does nothing")?);
            }
            if lane.points.len() > MOST_POINTS || lane.points.iter().any(|p| p.at > LONGEST) {
                return Err(format!("automation {} is too long", lane.id));
            }
            for point in &mut lane.points {
                point.value = limit(point.value, 0.0, 1.0);
            }
            settle_points(&mut lane.points);
        }
        self.lanes.retain(|l| !l.points.is_empty());
        let effects = &self.effects;
        self.lanes.retain(|lane| {
            let Target::Effect { effect, .. } = lane.target else {
                return true;
            };
            let there = effects.iter().any(|e| e.id == effect);
            if !there {
                warnings.push("automation of an effect that is not there was left out".into());
            }
            there
        });
        for i in (1..self.lanes.len()).rev() {
            let (before, after) = self.lanes.split_at(i);
            if before.iter().any(|l| l.target == after[0].target) {
                self.lanes.remove(i);
                warnings.push(format!(
                    "{}: one thing is automated twice, and the first is used",
                    self.title()
                ));
            }
        }
        Ok(())
    }
}

impl Pattern {
    fn check(&self, ids: &mut Ids) -> Result<(), String> {
        if !(SHORTEST_LOOP..=LONGEST).contains(&self.cycle) || self.offset >= self.cycle {
            return Err("a clip's loop is too short, or starts outside it".into());
        }
        if !(STRAIGHT..=MOST_SWING).contains(&self.swing) {
            return Err("a clip's swing is out of range".into());
        }
        for note in &self.notes {
            ids.add(note.id)?;
            if note.length == 0 || note.end() > LONGEST || !note.sounds() {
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

    const SONG: &str = r#"{"song":{"format":4,"next_id":15,
        "tempo":[{"at":0,"bpm":128.0},{"at":960,"bpm":90.0}],
        "meter":[{"at":0,"beats":4,"unit":4}],"loop":{"start":0,"end":3840,"on":true},"tracks":[
        {"id":1,"name":"Bass","gain_db":-3.0,"pan":0.5,"mute":false,"solo":false,
         "instrument":{"kind":"tern","patch":"a"},"effects":[
         {"id":12,"kind":"fx","effect":"compressor","on":false,"params":{"ratio":6.0,"threshold":-30.5},
          "key":{"track":5}},{"id":13,"kind":"shaper","on":true,"curve":[1,2]}],
         "clips":[{"id":2,"at":0,"length":7680,
         "content":{"kind":"notes","loop":3840,"offset":0,"notes":[
         {"id":3,"at":0,"length":480,"note":36,"velocity":0.8},
         {"id":4,"at":960,"length":480,"note":38,"velocity":0.5}]}}],"lanes":[
         {"id":7,"target":{"kind":"volume"},"points":[{"at":0,"value":0.5},{"at":0,"value":0.75}]},
         {"id":8,"target":{"kind":"param","param":"filter1.cutoff"},"points":[{"at":9,"value":1.0}]},
         {"id":9,"target":{"kind":"swing"},"points":[{"at":0,"value":0.25}]},
         {"id":10,"target":{"kind":"effect","effect":12,"param":"ratio"},"points":[{"at":0,"value":0.5}]}]},
        {"id":5,"name":"Later","gain_db":0.0,"pan":0.0,"mute":false,"solo":false,"frozen":true,
         "instrument":{"kind":"sampler","slices":[1,2]},"clips":[{"id":6,"at":0,"length":960,
         "content":{"kind":"audio","file":"x"}}]}],"effects":[{"id":14,"kind":"fx","effect":"eq","on":true}]},"patches":{"a":{"format":1}}}"#;

    fn notes(list: &[(u32, u32, u8)]) -> Pattern {
        let notes = list.iter().zip(1..);
        let mut pattern = Pattern {
            cycle: 3840,
            offset: 0,
            swing: STRAIGHT,
            notes: notes
                .map(|(&(at, length, note), id)| Note {
                    id,
                    at,
                    length,
                    note,
                    velocity: 1.0,
                    pitch: 0,
                    chance: 1.0,
                })
                .collect(),
        };
        pattern.settle();
        pattern
    }

    #[test]
    fn a_file_comes_back_the_same_with_what_it_does_not_know() {
        let (file, warnings) = File::parse(SONG).unwrap();
        assert_eq!(warnings.len(), 6, "{warnings:?}");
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
            r#"{"id":11,"at":500,"length":10,"content":{"kind":"x"}},{"id":6,"at":0"#,
        );
        let (file, _) = File::parse(&text).unwrap();
        let clips = &file.song.tracks[1].clips;
        assert_eq!((clips[0].id, clips[0].length), (6, 500));
        assert_eq!((clips[1].id, clips[1].length), (11, 10));
    }

    #[test]
    fn a_wrong_file_is_refused() {
        for (from, to) in [
            (r#""format":4,"next"#, r#""format":0,"next"#),
            (r#""format":4,"next"#, r#""format":5,"next"#),
            (r#""bpm":128.0"#, r#""bpm":null"#),
            (r#"{"at":0,"bpm":128.0},{"at":960,"bpm":90.0}"#, ""),
            (r#"{"at":0,"bpm":128.0},"#, ""),
            (r#""at":960,"bpm""#, r#""at":4294967295,"bpm""#),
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
            (r#""param":"filter1.cutoff""#, r#""param":3"#),
            (r#""effect":"compressor""#, r#""effect":"""#),
            (r#""threshold":-30.5"#, r#""threshold":"loud""#),
            (r#""id":13"#, r#""id":12"#),
            (r#""id":14"#, r#""id":12"#),
            (r#""id":7"#, r#""id":8"#),
            (r#""at":9,"value""#, r#""at":4294967295,"value""#),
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
            .replace(r#""value":1.0"#, r#""value":7"#)
            .replace(r#""threshold":-30.5"#, r#""threshold":1e99"#)
            .replace(r#""next_id":15"#, r#""next_id":2"#);
        let (file, _) = File::parse(&text).unwrap();
        assert_eq!(file.song.tempo[0].bpm, FASTEST);
        assert_eq!(file.song.tracks[0].gain_db, LOUDEST);
        assert_eq!(file.song.tracks[0].lanes[1].points[0].value, 1.0);
        assert_eq!(file.song.next_id, 15);
        let params = &file.song.tracks[0].effects[0].params;
        assert_eq!(params.keys().collect::<Vec<_>>(), ["ratio"]);
    }

    #[test]
    fn automation_goes_with_its_effect() {
        let text = SONG.replace(r#""effect":12,"param""#, r#""effect":14,"param""#);
        let (file, warnings) = File::parse(&text).unwrap();
        assert_eq!((warnings.len(), file.song.tracks[0].lanes.len()), (7, 3));
    }

    #[test]
    fn a_song_from_before_automation_opens() {
        let old = r#"{"song":{"format":1,"tempo":[{"at":0,"bpm":99}],"tracks":[{"id":1,
            "instrument":{"kind":"tern","patch":"a"}}]}}"#;
        let (file, warnings) = File::parse(old).unwrap();
        assert!(warnings.is_empty() && file.song.tracks[0].lanes.is_empty());
        assert_eq!((file.song.format, file.song.tempo.len()), (FORMAT, 1));
    }

    #[test]
    fn a_lane_is_put_in_order_with_at_most_a_jump_at_one_time() {
        let text = SONG
            .replace(
                r#"{"at":9,"value":1.0}"#,
                r#"{"at":9,"value":1},{"at":5,"value":0.1},{"at":9,"value":0.2},{"at":9,"value":0.3},
                   {"at":20,"value":0.4},{"at":20,"value":0.4}"#,
            )
            .replace(r#"{"kind":"swing"}"#, r#"{"kind":"volume"}"#)
            .replace(
                r#"{"at":960,"bpm":90.0}"#,
                r#"{"at":960,"bpm":50},{"at":4,"bpm":60},{"at":960,"bpm":70}"#,
            );
        let (file, warnings) = File::parse(&text).unwrap();
        assert!(warnings.iter().any(|w| w.contains("twice")), "{warnings:?}");
        let lanes = &file.song.tracks[0].lanes;
        assert_eq!(lanes.iter().map(|l| l.id).collect::<Vec<_>>(), [7, 8, 10]);
        let points: Vec<_> = lanes[1].points.iter().map(|p| (p.at, p.value)).collect();
        assert_eq!(points, [(5, 0.1), (9, 1.0), (9, 0.3), (20, 0.4)]);
        let tempo: Vec<_> = file.song.tempo.iter().map(|t| (t.at, t.bpm)).collect();
        assert_eq!(tempo, [(0, 128.0), (4, 60.0), (960, 70.0)]);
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
