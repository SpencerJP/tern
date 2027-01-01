//! Changing a song, and undoing it. What is kept for undo is only what an edit took out and put
//! in, so its size depends on the edit and not on the song.

mod clips;
mod effects;
mod lanes;
mod pads;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::document::{
    Clip, Content, Cycle, FASTEST, Id, Instrument, LONGEST, LOUDEST, Lane, MOST_TEMPOS,
    MOST_TRACKS, Note, Pattern, Point, QUIETEST, SHORTEST_LOOP, SLOWEST, Song, TICKS, Target,
    Tempo, Track,
};
use crate::document::{MOST_SWING, STRAIGHT, certain, is_certain, is_unshifted};
use crate::pads::{Pad, settle_pads};
pub use clips::{NewClip, Place, Span};

/// The most steps kept for undo.
const STEPS: usize = 500;
const NO_TEMPO: &str = "there is no such tempo change, or it is the first";
/// The most letters in a track's name.
pub(crate) const LONGEST_NAME: usize = 60;

/// A note that has no ID yet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct NewNote {
    pub at: u32,
    pub length: u32,
    pub note: u8,
    pub velocity: f32,
    #[serde(default, skip_serializing_if = "is_unshifted")]
    pub pitch: i8,
    #[serde(default = "certain", skip_serializing_if = "is_certain")]
    pub chance: f32,
}

/// What a track's row in the mixer says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Settings {
    /// Empty to go by its preset's.
    pub name: String,
    pub gain_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    #[serde(default)]
    pub frozen: bool,
}

/// One thing a person did. The page sends these.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
pub enum Edit {
    #[serde(rename = "notes.add")]
    AddNotes { clip: Id, notes: Vec<NewNote> },
    /// Each note as it is to be, found by its ID.
    #[serde(rename = "notes.change")]
    ChangeNotes { clip: Id, notes: Vec<Note> },
    #[serde(rename = "notes.remove")]
    RemoveNotes { clip: Id, ids: Vec<Id> },
    /// Clips cut away what they are put on top of.
    #[serde(rename = "clips.add")]
    AddClips { clips: Vec<NewClip> },
    #[serde(rename = "clips.copy")]
    CopyClips { clips: Vec<Place> },
    #[serde(rename = "clips.move")]
    MoveClips { clips: Vec<Place> },
    #[serde(rename = "clips.trim")]
    TrimClips { clips: Vec<Span> },
    /// Cuts those that `at` is inside in two.
    #[serde(rename = "clips.split")]
    SplitClips { clips: Vec<Id>, at: u32 },
    #[serde(rename = "clips.remove")]
    RemoveClips { clips: Vec<Id> },
    /// How much of a clip's notes repeats. `fill` copies them into any new room.
    #[serde(rename = "clip.loop")]
    LoopClip {
        clip: Id,
        #[serde(rename = "loop")]
        cycle: u32,
        fill: bool,
    },
    #[serde(rename = "clip.swing")]
    SwingClip { clip: Id, swing: u8 },
    /// The tempo from a time on, until the next change.
    #[serde(rename = "tempo.set")]
    SetTempo { at: u32, bpm: f64 },
    #[serde(rename = "tempo.move")]
    MoveTempo { from: u32, to: u32 },
    /// The one before it goes on. The first cannot be removed or moved.
    #[serde(rename = "tempo.remove")]
    RemoveTempo { at: u32 },
    /// The part that repeats.
    #[serde(rename = "loop")]
    Loop { start: u32, end: u32, on: bool },
    /// A new track with an empty clip, under this one or at the bottom. It is a drum track if it
    /// has `pads`, and a synth if not.
    #[serde(rename = "track.add")]
    AddTrack {
        after: Option<Id>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pads: Option<Vec<Pad>>,
    },
    #[serde(rename = "track.remove")]
    RemoveTrack { track: Id },
    /// `to` is its place in the list, from 0. Past the end is the bottom.
    #[serde(rename = "track.move")]
    MoveTrack { track: Id, to: u32 },
    /// Automates one more thing.
    #[serde(rename = "lane.add")]
    AddLane {
        track: Id,
        target: Target,
        points: Vec<Point>,
    },
    #[serde(rename = "lane.remove")]
    RemoveLane { lane: Id },
    /// Puts `points`, by time, in place of those from `start` to `end`, both included. A lane that
    /// has none left is removed.
    #[serde(rename = "lane.draw")]
    DrawLane {
        lane: Id,
        start: u32,
        end: u32,
        points: Vec<Point>,
    },
    /// Puts one at a place in a track's effects, from 0, or after them. `params` are all it has.
    #[serde(rename = "effect.add")]
    AddEffect {
        track: Id,
        effect: String,
        #[ts(type = "{ [param: string]: number }")]
        params: BTreeMap<String, f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<u32>,
    },
    /// Turns some of its knobs, and leaves the others.
    #[serde(rename = "effect.set")]
    SetEffect {
        effect: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<bool>,
        #[serde(default)]
        #[ts(type = "{ [param: string]: number }")]
        params: BTreeMap<String, f32>,
    },
    #[serde(rename = "effect.move")]
    MoveEffect { effect: Id, to: u32 },
    /// Its automation goes with it.
    #[serde(rename = "effect.remove")]
    RemoveEffect { effect: Id },
    #[serde(rename = "track.set")]
    SetTrack { track: Id, settings: Settings },
    /// Which stored patch a track plays. Not a step to undo: the synth has an undo of its own.
    #[serde(rename = "track.patch")]
    Patch {
        track: Id,
        patch: String,
        /// The note of the pad, on a drum track.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pad: Option<u8>,
    },
    /// What the patch it plays is called. No step to undo either.
    #[serde(rename = "track.preset")]
    Preset {
        track: Id,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pad: Option<u8>,
    },
    #[serde(rename = "pad.add")]
    AddPad { track: Id, pad: Pad },
    /// The pad on `note` as it is to be, which may be on another note.
    #[serde(rename = "pad.set")]
    SetPad { track: Id, note: u8, pad: Pad },
    #[serde(rename = "pad.remove")]
    RemovePad { track: Id, note: u8 },
    /// Every pad of a drum track at once.
    #[serde(rename = "drums.kit")]
    Kit { track: Id, pads: Vec<Pad> },
    /// All the variations of its sound that a track has from now on, and which one it plays. This is
    /// a step to undo, and gives each as it sounded last.
    #[serde(rename = "track.variants")]
    Variants {
        track: Id,
        patch: String,
        variants: Vec<Variant>,
    },
}

/// The most variations a track can have.
const MOST_VARIANTS: usize = 8;

/// A sound that a track can turn to. These are kept beside a song and are no part of it: a file has
/// only the one in use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Variant {
    pub name: String,
    /// The key of its patch.
    pub patch: String,
    /// What that is called.
    #[serde(default)]
    pub preset: String,
}

/// What a track can play, and what of that it does.
#[derive(Debug, Clone, PartialEq)]
struct Sounds {
    patch: String,
    variants: Vec<Variant>,
}

/// What an edit did, so that it can be done backwards.
#[derive(Debug, Clone, PartialEq)]
enum Change {
    /// The notes that were there and those that took their place. One that changed is in both.
    Notes {
        clip: Id,
        out: Vec<Note>,
        put: Vec<Note>,
    },
    Clips(clips::Clips),
    /// The whole list, which is short.
    Tempo {
        from: Vec<Tempo>,
        to: Vec<Tempo>,
    },
    /// A lane that was taken out of a track or put in, and its place there.
    Lane {
        track: Id,
        at: usize,
        out: Option<Box<Lane>>,
        put: Option<Box<Lane>>,
    },
    /// The points that were there between two times, and those there now.
    Points {
        lane: Id,
        span: (u32, u32),
        out: Vec<Point>,
        put: Vec<Point>,
    },
    Loop {
        from: Option<Cycle>,
        to: Option<Cycle>,
    },
    /// The track as it was put in, but with the patch it has now.
    Added {
        at: usize,
        track: Box<Track>,
    },
    Removed {
        at: usize,
        track: Box<Track>,
    },
    Moved {
        from: usize,
        to: usize,
    },
    Set {
        track: Id,
        from: Settings,
        to: Settings,
    },
    /// The whole list, which is short.
    Pads {
        track: Id,
        from: Vec<Pad>,
        to: Vec<Pad>,
    },
    /// The whole list, which is short.
    Effects {
        track: Id,
        from: effects::Row,
        to: effects::Row,
    },
    Swing {
        clip: Id,
        from: u8,
        to: u8,
    },
    Sounds {
        track: Id,
        from: Sounds,
        to: Sounds,
    },
}

impl Change {
    fn is_empty(&self) -> bool {
        match self {
            Self::Notes { out, put, .. } => out.is_empty() && put.is_empty(),
            Self::Clips(clips) => clips.is_empty(),
            Self::Tempo { from, to } => from == to,
            Self::Loop { from, to } => from == to,
            Self::Moved { from, to } => from == to,
            Self::Set { from, to, .. } => from == to,
            Self::Pads { from, to, .. } => from == to,
            Self::Effects { from, to, .. } => from == to,
            Self::Swing { from, to, .. } => from == to,
            Self::Sounds { from, to, .. } => from == to,
            Self::Points { out, put, .. } => out == put,
            Self::Added { .. } | Self::Removed { .. } | Self::Lane { .. } => false,
        }
    }

    /// Moves where this change ends to where `next` does, if both are of one slider. Says whether
    /// it did.
    fn take_on(&mut self, next: &Self) -> bool {
        match (self, next) {
            (
                Self::Set { track, to, .. },
                Self::Set {
                    track: same,
                    to: end,
                    ..
                },
            ) if track == same => to.clone_from(end),
            (
                Self::Pads { track, to, .. },
                Self::Pads {
                    track: same,
                    to: end,
                    ..
                },
            ) if track == same => to.clone_from(end),
            (
                Self::Effects { track, to, .. },
                Self::Effects {
                    track: same,
                    to: end,
                    ..
                },
            ) if track == same && to.lanes.is_none() && end.lanes.is_none() => to.clone_from(end),
            (
                Self::Swing { clip, to, .. },
                Self::Swing {
                    clip: same,
                    to: end,
                    ..
                },
            ) if clip == same => *to = *end,
            _ => return false,
        }
        true
    }

    fn reversed(self) -> Self {
        match self {
            Self::Notes { clip, out, put } => Self::Notes {
                clip,
                out: put,
                put: out,
            },
            Self::Clips(clips) => Self::Clips(clips.reversed()),
            Self::Tempo { from, to } => Self::Tempo { from: to, to: from },
            Self::Loop { from, to } => Self::Loop { from: to, to: from },
            Self::Lane {
                track,
                at,
                out,
                put,
            } => Self::Lane {
                track,
                at,
                out: put,
                put: out,
            },
            Self::Points {
                lane,
                span,
                out,
                put,
            } => Self::Points {
                lane,
                span,
                out: put,
                put: out,
            },
            Self::Added { at, track } => Self::Removed { at, track },
            Self::Removed { at, track } => Self::Added { at, track },
            Self::Moved { from, to } => Self::Moved { from: to, to: from },
            Self::Set { track, from, to } => Self::Set {
                track,
                from: to,
                to: from,
            },
            Self::Pads { track, from, to } => Self::Pads {
                track,
                from: to,
                to: from,
            },
            Self::Sounds { track, from, to } => Self::Sounds {
                track,
                from: to,
                to: from,
            },
            Self::Effects { track, from, to } => Self::Effects {
                track,
                from: to,
                to: from,
            },
            Self::Swing { clip, from, to } => Self::Swing {
                clip,
                from: to,
                to: from,
            },
        }
    }
}

/// A change, and whether undoing it also undoes the one before.
struct Step {
    /// Later ones have a higher one.
    number: u32,
    change: Change,
    joined: bool,
}

/// What the page needs to know after an edit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Done {
    /// The notes or clips it made, in the order they were asked for, or the track or the lane.
    pub ids: Vec<Id>,
    /// The tracks whose notes are different now, or that are new.
    pub tracks: Vec<Id>,
    /// The tracks whose automation is different now.
    pub lanes: Vec<Id>,
    /// The tracks that have turned to another variation of their sound.
    pub sounds: Vec<Id>,
}

/// A song being worked on. It always keeps the rules a song read from a file does.
pub struct Editor {
    song: Song,
    /// By track, which may be one that undo can bring back. What the patches are called can be out
    /// of date here.
    variants: BTreeMap<Id, Vec<Variant>>,
    /// What patches are called, by their keys.
    called: HashMap<String, String>,
    done: VecDeque<Step>,
    undone: Vec<Step>,
    /// How many steps there have been.
    made: u32,
}

/// Whether a track can have these, playing this one.
fn check_variants(patch: &str, variants: &[Variant]) -> Result<(), String> {
    if variants.len() > MOST_VARIANTS {
        return Err(format!("a track has at most {MOST_VARIANTS} variations"));
    }
    if !variants.iter().any(|v| v.patch == patch) {
        return Err("there is no such variation".into());
    }
    let mut seen = HashSet::new();
    for Variant { name, patch, .. } in variants {
        if name.is_empty() || patch.is_empty() {
            return Err("a variation needs a name and a patch".into());
        }
        if !seen.insert((0, name.to_lowercase())) || !seen.insert((1, patch.clone())) {
            return Err(format!("there already is a variation \"{name}\""));
        }
    }
    Ok(())
}

fn short(name: &str) -> String {
    name.trim().chars().take(LONGEST_NAME).collect()
}

fn check(note: &Note, pattern: &Pattern) -> Result<(), String> {
    if note.length == 0 || note.end() > LONGEST || !note.sounds() {
        return Err("that is not a note".into());
    }
    if note.at >= pattern.cycle {
        return Err("the note is past the end of its clip".into());
    }
    Ok(())
}

/// The places in the list of the points from `start` to `end`, both included.
fn point_in(points: &[Point], start: u32, end: u32) -> std::ops::Range<usize> {
    let from = points.partition_point(|p| p.at < start);
    from..points.partition_point(|p| p.at <= end).max(from)
}

fn settings(track: &Track) -> Settings {
    Settings {
        name: track.name.clone(),
        gain_db: track.gain_db,
        pan: track.pan,
        mute: track.mute,
        solo: track.solo,
        frozen: track.frozen,
    }
}

impl Editor {
    /// `song` must be settled, as one read by `File::parse` is.
    pub fn new(song: Song) -> Self {
        Self {
            song,
            variants: BTreeMap::new(),
            called: HashMap::new(),
            done: VecDeque::new(),
            undone: Vec::new(),
            made: 0,
        }
    }

    /// Gives a song just opened the variations that were kept beside it, but for those of a track
    /// that has gone or now plays something else.
    pub fn recall(&mut self, kept: BTreeMap<Id, Vec<Variant>>) {
        for (track, variants) in kept {
            let found = self.song.tracks.iter().find(|t| t.id == track);
            let Some(Instrument::Tern { patch, .. }) = found.map(|t| &t.instrument) else {
                continue;
            };
            if check_variants(patch, &variants).is_ok() {
                for v in &variants {
                    self.called.insert(v.patch.clone(), v.preset.clone());
                }
                self.variants.insert(track, variants);
            }
        }
    }

    /// The variations of a track's sound, or none if there is only the one.
    pub fn variants(&self, track: Id) -> Vec<Variant> {
        let mut variants = self.variants.get(&track).cloned().unwrap_or_default();
        for v in &mut variants {
            if let Some(name) = self.called.get(&v.patch) {
                v.preset.clone_from(name);
            }
        }
        variants
    }

    /// The same of every track, to keep beside the song.
    pub fn all_variants(&self) -> BTreeMap<Id, Vec<Variant>> {
        let tracks = self.song.tracks.iter().map(|t| (t.id, self.variants(t.id)));
        tracks.filter(|(_, v)| !v.is_empty()).collect()
    }

    /// The numbers of the steps to undo and to redo next, or 0 for none.
    pub fn next(&self) -> (u32, u32) {
        let number = |step: Option<&Step>| step.map_or(0, |s| s.number);
        (number(self.done.back()), number(self.undone.last()))
    }

    pub fn song(&self) -> &Song {
        &self.song
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// Where a track is in the list.
    fn place(&self, track: Id) -> Result<usize, String> {
        let place = self.song.tracks.iter().position(|t| t.id == track);
        place.ok_or_else(|| "there is no such track".into())
    }

    /// Changes what a track plays, also where undo or redo would bring the track back with the same
    /// sound.
    fn set_synth(
        &mut self,
        track: Id,
        set: impl Fn(&mut String, &mut String),
    ) -> Result<(), String> {
        let patch = |t: &Track| match &t.instrument {
            Instrument::Tern { patch, .. } => Some(patch.clone()),
            Instrument::Drums { .. } | Instrument::Unknown(_) => None,
        };
        let now = self.song.tracks.iter().find(|t| t.id == track).map(patch);
        let steps = self.done.iter_mut().chain(&mut self.undone);
        let kept = steps.filter_map(|step| match &mut step.change {
            Change::Added { track, .. } | Change::Removed { track, .. } => Some(&mut **track),
            _ => None,
        });
        let mut found = false;
        for t in self.song.tracks.iter_mut().chain(kept) {
            if t.id == track
                && now.as_ref().is_none_or(|now| *now == patch(t))
                && let Instrument::Tern { patch, preset } = &mut t.instrument
            {
                set(patch, preset);
                found = true;
            }
        }
        if found {
            Ok(())
        } else {
            Err("there is no such synth".into())
        }
    }

    fn pattern(&mut self, clip: Id) -> Option<(Id, &mut Pattern)> {
        self.song.tracks.iter_mut().find_map(|track| {
            let id = track.id;
            let found = track.clips.iter_mut().find(|c| c.id == clip)?;
            match &mut found.content {
                Content::Notes(pattern) => Some((id, pattern)),
                Content::Unknown(_) => None,
            }
        })
    }

    /// Does it wholly or not at all.
    pub fn edit(&mut self, edit: Edit) -> Result<Done, String> {
        self.step(edit, false)
    }

    /// As `edit`, but one step for undo with the edit before it.
    pub fn join(&mut self, edit: Edit) -> Result<Done, String> {
        self.step(edit, true)
    }

    fn step(&mut self, edit: Edit, joined: bool) -> Result<Done, String> {
        let mut ids = Vec::new();
        let change = match edit {
            Edit::AddNotes { clip, notes } => {
                let first = self.song.next_id;
                let count = u32::try_from(notes.len()).map_err(|_| "too many notes")?;
                let after = first
                    .checked_add(count)
                    .ok_or("the song has run out of IDs")?;
                let added = notes.iter().zip(first..).map(|(new, id)| Note {
                    id,
                    at: new.at,
                    length: new.length,
                    note: new.note,
                    velocity: new.velocity,
                    pitch: new.pitch,
                    chance: new.chance,
                });
                let change = self.replace(clip, &HashSet::new(), added.collect())?;
                self.song.next_id = after;
                ids.extend(first..after);
                change
            }
            Edit::ChangeNotes { clip, notes } => {
                let changed = notes.iter().map(|n| n.id).collect();
                self.replace(clip, &changed, notes)?
            }
            Edit::RemoveNotes { clip, ids } => {
                self.replace(clip, &ids.into_iter().collect(), Vec::new())?
            }
            Edit::AddClips { clips } => {
                let (change, made) = self.add_clips(clips)?;
                ids = made;
                change
            }
            Edit::CopyClips { clips } => {
                let (change, made) = self.copy_clips(&clips)?;
                ids = made;
                change
            }
            Edit::SplitClips { clips, at } => {
                let (change, made) = self.split_clips(&clips, at)?;
                ids = made;
                change
            }
            Edit::MoveClips { clips } => self.move_clips(&clips)?,
            Edit::TrimClips { clips } => self.trim_clips(&clips)?,
            Edit::RemoveClips { clips } => self.remove_clips(&clips)?,
            Edit::LoopClip { clip, cycle, fill } => self.loop_clip(clip, cycle, fill)?,
            Edit::SetTempo { at, bpm } => self.set_tempo(None, at, Some(bpm))?,
            Edit::MoveTempo { from, to } => {
                let tempo = self.song.tempo.iter().find(|t| t.at == from);
                let bpm = tempo.ok_or(NO_TEMPO)?.bpm;
                self.set_tempo(Some(from), to, Some(bpm))?
            }
            Edit::RemoveTempo { at } => self.set_tempo(Some(at), at, None)?,
            Edit::AddLane {
                track,
                target,
                points,
            } => {
                let (change, lane) = self.add_lane(track, target, points)?;
                ids.push(lane);
                change
            }
            Edit::RemoveLane { lane } => self.remove_lane(lane)?,
            Edit::DrawLane {
                lane,
                start,
                end,
                points,
            } => self.draw_lane(lane, (start, end), points)?,
            Edit::Loop { start, end, on } => {
                if end > LONGEST || end.saturating_sub(start) < SHORTEST_LOOP {
                    return Err("the loop must end after it starts".into());
                }
                Change::Loop {
                    from: self.song.cycle,
                    to: Some(Cycle { start, end, on }),
                }
            }
            Edit::Patch { track, patch, pad } => {
                match pad {
                    Some(note) => {
                        self.set_pad_synth(track, note, |key, _| patch.clone_into(key))?;
                    }
                    None => {
                        let variants = self.variants.get(&track);
                        if variants.is_some_and(|all| all.iter().all(|v| v.patch != patch)) {
                            return Err("that is none of the track's variations".into());
                        }
                        self.set_synth(track, |key, _| patch.clone_into(key))?;
                    }
                }
                return Ok(Done::default());
            }
            Edit::Preset { track, name, pad } => {
                let name = short(&name);
                let set = |_: &mut String, preset: &mut String| name.clone_into(preset);
                match pad {
                    Some(note) => self.set_pad_synth(track, note, set)?,
                    None => {
                        self.set_synth(track, set)?;
                        let found = self.song.tracks.iter().find(|t| t.id == track);
                        if let Some(Instrument::Tern { patch, .. }) = found.map(|t| &t.instrument) {
                            self.called.insert(patch.clone(), name);
                        }
                    }
                }
                return Ok(Done::default());
            }
            Edit::AddEffect {
                track,
                effect,
                params,
                at,
            } => {
                let (change, id) = self.add_effect(track, effect, params, at)?;
                ids.push(id);
                change
            }
            Edit::SetEffect { effect, on, params } => self.set_effect(effect, on, params)?,
            Edit::MoveEffect { effect, to } => self.move_effect(effect, to)?,
            Edit::RemoveEffect { effect } => self.remove_effect(effect)?,
            Edit::AddPad { track, pad } => self.add_pad(track, pad)?,
            Edit::SetPad { track, note, pad } => self.set_pad(track, note, pad)?,
            Edit::RemovePad { track, note } => self.remove_pad(track, note)?,
            Edit::Kit { track, pads } => self.set_kit(track, pads)?,
            Edit::SwingClip { clip, swing } => {
                if !(STRAIGHT..=MOST_SWING).contains(&swing) {
                    return Err("that is not a swing".into());
                }
                let (_, pattern) = self.pattern(clip).ok_or("there is no such clip")?;
                Change::Swing {
                    clip,
                    from: pattern.swing,
                    to: swing,
                }
            }
            Edit::Variants {
                track,
                patch,
                mut variants,
            } => {
                let at = self.place(track)?;
                let Instrument::Tern { patch: now, .. } = &self.song.tracks[at].instrument else {
                    return Err("there is no such synth".into());
                };
                for v in &mut variants {
                    v.name = short(&v.name);
                }
                check_variants(&patch, &variants)?;
                let from = Sounds {
                    patch: now.clone(),
                    variants: self.variants(track),
                };
                for v in &mut variants {
                    let known = self.called.entry(v.patch.clone());
                    let name = known.or_insert_with(|| short(&v.preset));
                    v.preset.clone_from(name);
                }
                let to = Sounds { patch, variants };
                Change::Sounds { track, from, to }
            }
            Edit::AddTrack { after, pads } => {
                let at = match after {
                    Some(track) => self.place(track)? + 1,
                    None => self.song.tracks.len(),
                };
                if self.song.tracks.len() >= MOST_TRACKS {
                    return Err(format!("a song has at most {MOST_TRACKS} tracks"));
                }
                let id = self.song.next_id;
                let after = id.checked_add(2).ok_or("the song has run out of IDs")?;
                let mut track = Box::new(Track::new(id, id + 1, String::new()));
                if let Some(mut pads) = pads {
                    settle_pads(&mut pads)?;
                    // A beat is a bar long as a rule, and its steps show one.
                    if let Content::Notes(pattern) = &mut track.clips[0].content {
                        pattern.cycle =
                            self.song.meter.first().map_or(4 * TICKS, crate::Meter::bar);
                    }
                    track.instrument = Instrument::Drums { pads };
                }
                self.song.next_id = after;
                ids.push(id);
                Change::Added { at, track }
            }
            Edit::RemoveTrack { track } => {
                let at = self.place(track)?;
                let track = Box::new(self.song.tracks[at].clone());
                Change::Removed { at, track }
            }
            Edit::MoveTrack { track, to } => {
                let last = self.song.tracks.len().saturating_sub(1);
                Change::Moved {
                    from: self.place(track)?,
                    to: usize::try_from(to).unwrap_or(last).min(last),
                }
            }
            Edit::SetTrack {
                track,
                settings: to,
            } => {
                let from = settings(&self.song.tracks[self.place(track)?]);
                if !to.gain_db.is_finite() || !to.pan.is_finite() {
                    return Err("that is not a number".into());
                }
                let to = Settings {
                    name: short(&to.name),
                    gain_db: to.gain_db.clamp(QUIETEST, LOUDEST),
                    pan: to.pan.clamp(-1.0, 1.0),
                    ..to
                };
                Change::Set { track, from, to }
            }
        };
        let mut done = Done {
            ids,
            ..Done::default()
        };
        if !change.is_empty() {
            let end = self.end();
            self.apply(&change, &mut done);
            let after = self.end();
            self.undone.clear();
            // A slider sends every place it passes. Only where it ends is worth keeping.
            if joined
                && let Some(last) = self.done.back_mut()
                && last.change.take_on(&change)
            {
                return Ok(done);
            }
            self.push(change, joined);
            // The loop goes on being all of the song, until someone has it be a part.
            if let Some(from) = self.song.cycle
                && after != end
                && after >= SHORTEST_LOOP
                && from.start == 0
                && (from.end == end || end == 0)
            {
                let to = Some(Cycle { end: after, ..from });
                let from = Some(from);
                let change = Change::Loop { from, to };
                self.apply(&change, &mut done);
                self.push(change, true);
            }
        }
        Ok(done)
    }

    fn push(&mut self, change: Change, joined: bool) {
        if self.done.len() == STEPS {
            self.done.pop_front();
            // Not the end of a step without its beginning.
            while self.done.front().is_some_and(|s| s.joined) {
                self.done.pop_front();
            }
        }
        let joined = joined && !self.done.is_empty();
        self.made += 1;
        self.done.push_back(Step {
            number: self.made,
            change,
            joined,
        });
    }

    /// Where the last clip ends, or 0.
    fn end(&self) -> u32 {
        let clips = self.song.tracks.iter().flat_map(|t| &t.clips);
        clips.map(Clip::end).max().unwrap_or(0)
    }

    /// Takes out the change at `out`, and puts one at `at` if there is a `bpm`.
    fn set_tempo(&self, out: Option<u32>, at: u32, bpm: Option<f64>) -> Result<Change, String> {
        let from = self.song.tempo.clone();
        let mut to = from.clone();
        if let Some(out) = out {
            // Without the first there would be no tempo at the start.
            if out == 0 || at == 0 || !from.iter().any(|t| t.at == out) {
                return Err(NO_TEMPO.into());
            }
            to.retain(|t| t.at != out);
        }
        if let Some(bpm) = bpm {
            if !bpm.is_finite() || at > LONGEST {
                return Err("that is not a tempo".into());
            }
            to.retain(|t| t.at != at);
            let bpm = bpm.clamp(SLOWEST, FASTEST);
            to.insert(to.partition_point(|t| t.at < at), Tempo { at, bpm });
        }
        if to.len() > MOST_TEMPOS {
            return Err(format!("a song has at most {MOST_TEMPOS} tempo changes"));
        }
        Ok(Change::Tempo { from, to })
    }

    /// Works out what it takes to put `new` in place of the notes in `old`, all of which must be
    /// there. Other notes give way to the new ones.
    fn replace(&mut self, clip: Id, old: &HashSet<Id>, new: Vec<Note>) -> Result<Change, String> {
        let (_, pattern) = self.pattern(clip).ok_or("there is no such clip")?;
        for note in &new {
            check(note, pattern)?;
        }
        let before: HashMap<Id, Note> = pattern.notes.iter().map(|n| (n.id, *n)).collect();
        if old.iter().any(|id| !before.contains_key(id)) {
            return Err("there is no such note".into());
        }
        // Where two start together, the one that was not touched goes.
        let taken: HashSet<(u32, u8)> = new.iter().map(|n| (n.at, n.note)).collect();
        let mut after = pattern.clone();
        after
            .notes
            .retain(|n| !old.contains(&n.id) && !taken.contains(&(n.at, n.note)));
        after.notes.extend(new);
        after.settle();

        let mut left = before;
        let mut change = (Vec::new(), Vec::new());
        for note in after.notes {
            match left.remove(&note.id) {
                Some(same) if same == note => {}
                was => {
                    change.0.extend(was);
                    change.1.push(note);
                }
            }
        }
        change.0.extend(left.into_values());
        Ok(Change::Notes {
            clip,
            out: change.0,
            put: change.1,
        })
    }

    /// Adds the tracks whose notes or automation it changed.
    fn apply(&mut self, change: &Change, done: &mut Done) {
        match change {
            Change::Notes { clip, out, put } => {
                let Some((track, pattern)) = self.pattern(*clip) else {
                    return;
                };
                let out: HashSet<Id> = out.iter().map(|n| n.id).collect();
                pattern.notes.retain(|n| !out.contains(&n.id));
                pattern.notes.extend(put);
                pattern.settle();
                done.tracks.push(track);
            }
            Change::Clips(clips) => done.tracks.extend(clips.apply(&mut self.song.tracks)),
            Change::Tempo { to, .. } => self.song.tempo.clone_from(to),
            Change::Lane {
                track,
                at,
                out,
                put,
            } => {
                let mut tracks = self.song.tracks.iter_mut();
                let Some(t) = tracks.find(|t| t.id == *track) else {
                    return;
                };
                if let Some(out) = out {
                    t.lanes.retain(|l| l.id != out.id);
                }
                if let Some(put) = put {
                    t.lanes.insert((*at).min(t.lanes.len()), (**put).clone());
                }
                done.lanes.push(*track);
            }
            Change::Points {
                lane,
                span: (start, end),
                put,
                ..
            } => {
                if let Ok((track, at)) = self.find_lane(*lane) {
                    let track = &mut self.song.tracks[track];
                    let points = &mut track.lanes[at].points;
                    let range = point_in(points, *start, *end);
                    points.splice(range, put.iter().copied());
                    done.lanes.push(track.id);
                }
            }
            Change::Loop { to, .. } => self.song.cycle = *to,
            Change::Added { at, track } => {
                let at = (*at).min(self.song.tracks.len());
                self.song.tracks.insert(at, (**track).clone());
                done.tracks.push(track.id);
            }
            Change::Removed { track, .. } => self.song.tracks.retain(|t| t.id != track.id),
            Change::Moved { from, to } => {
                let track = self.song.tracks.remove(*from);
                self.song.tracks.insert(*to, track);
            }
            Change::Set { track, to, .. } => {
                let mut tracks = self.song.tracks.iter_mut();
                if let Some(t) = tracks.find(|t| t.id == *track) {
                    t.name.clone_from(&to.name);
                    (t.gain_db, t.pan) = (to.gain_db, to.pan);
                    (t.mute, t.solo, t.frozen) = (to.mute, to.solo, to.frozen);
                }
            }
            Change::Sounds { track, to, .. } => {
                let mut tracks = self.song.tracks.iter_mut();
                if let Some(t) = tracks.find(|t| t.id == *track)
                    && let Instrument::Tern { patch, preset } = &mut t.instrument
                {
                    if *patch != to.patch {
                        done.sounds.push(*track);
                        patch.clone_from(&to.patch);
                    }
                    if let Some(name) = self.called.get(patch) {
                        preset.clone_from(name);
                    }
                }
                if to.variants.is_empty() {
                    self.variants.remove(track);
                } else {
                    self.variants.insert(*track, to.variants.clone());
                }
            }
            Change::Effects { track, to, .. } => {
                let mut tracks = self.song.tracks.iter_mut();
                if let Some(t) = tracks.find(|t| t.id == *track) {
                    t.effects.clone_from(&to.effects);
                    if let Some(lanes) = &to.lanes {
                        t.lanes.clone_from(lanes);
                        done.lanes.push(*track);
                    }
                }
            }
            Change::Pads { track, from, to } => {
                let mut tracks = self.song.tracks.iter_mut();
                if let Some(t) = tracks.find(|t| t.id == *track)
                    && let Instrument::Drums { pads: now } = &mut t.instrument
                {
                    pads::put(now, from, to);
                }
            }
            Change::Swing { clip, to, .. } => {
                if let Some((track, pattern)) = self.pattern(*clip) {
                    pattern.swing = *to;
                    done.tracks.push(track);
                }
            }
        }
    }

    /// Does nothing if there is nothing to undo.
    pub fn undo(&mut self) -> Done {
        let mut done = Done::default();
        while let Some(step) = self.done.pop_back() {
            self.apply(&step.change.clone().reversed(), &mut done);
            let more = step.joined;
            self.undone.push(step);
            if !more {
                break;
            }
        }
        Self::changed(done)
    }

    pub fn redo(&mut self) -> Done {
        let mut done = Done::default();
        while let Some(step) = self.undone.pop() {
            self.apply(&step.change, &mut done);
            self.done.push_back(step);
            if !self.undone.last().is_some_and(|s| s.joined) {
                break;
            }
        }
        Self::changed(done)
    }

    fn changed(mut done: Done) -> Done {
        for tracks in [&mut done.tracks, &mut done.lanes, &mut done.sounds] {
            tracks.sort_unstable();
            tracks.dedup();
        }
        done
    }

    pub fn clip(&self, id: Id) -> Option<&Clip> {
        let mut clips = self.song.tracks.iter().flat_map(|t| &t.clips);
        clips.find(|c| c.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{File, compile};

    fn editor() -> Editor {
        Editor::new(Song::start())
    }

    const CLIP: Id = 2;

    fn new(at: u32, length: u32, note: u8) -> NewNote {
        NewNote {
            at,
            length,
            note,
            velocity: 0.8,
            pitch: 0,
            chance: 1.0,
        }
    }

    fn add(editor: &mut Editor, notes: &[NewNote]) -> Vec<Id> {
        let notes = notes.to_vec();
        editor
            .edit(Edit::AddNotes { clip: CLIP, notes })
            .unwrap()
            .ids
    }

    fn notes(editor: &Editor) -> Vec<Note> {
        match &editor.clip(CLIP).unwrap().content {
            Content::Notes(pattern) => pattern.notes.clone(),
            Content::Unknown(_) => unreachable!(),
        }
    }

    fn places(editor: &Editor) -> Vec<(u32, u32, u8)> {
        let notes = notes(editor);
        notes.iter().map(|n| (n.at, n.length, n.note)).collect()
    }

    #[test]
    fn the_note_just_put_somewhere_is_the_one_that_stays() {
        let mut editor = editor();
        let ids = add(&mut editor, &[new(0, 960, 60), new(1920, 240, 60)]);
        let mut first = notes(&editor)[0];
        // Onto the other's start, where the older would win by ID alone.
        first.at = 1920;
        let edit = Edit::ChangeNotes {
            clip: CLIP,
            notes: vec![first],
        };
        editor.edit(edit).unwrap();
        assert_eq!(notes(&editor), [first]);
        assert_eq!(first.id, ids[0]);
        // Into the middle of it, which cuts it short.
        add(&mut editor, &[new(2400, 240, 60)]);
        assert_eq!(places(&editor), [(1920, 480, 60), (2400, 240, 60)]);
        // Both the notes it changed come back whole.
        editor.undo();
        editor.undo();
        assert_eq!(places(&editor), [(0, 960, 60), (1920, 240, 60)]);
    }

    fn point(at: u32, value: f32) -> Point {
        Point { at, value }
    }

    fn lane(points: Vec<Point>) -> Edit {
        Edit::AddLane {
            track: 1,
            target: Target::Volume,
            points,
        }
    }

    fn drawn(editor: &Editor) -> Vec<(u32, f32)> {
        let lanes = editor.song().tracks[0].lanes.iter();
        let points = lanes.flat_map(|l| &l.points);
        points.map(|p| (p.at, p.value)).collect()
    }

    #[test]
    fn a_lane_is_drawn_a_stretch_at_a_time() {
        let mut editor = editor();
        let first = lane(vec![point(0, 0.0), point(960, 1.0)]);
        let done = editor.edit(first).unwrap();
        let id = done.ids[0];
        assert_eq!((done.tracks, done.lanes), (vec![], vec![1]));
        assert!(editor.edit(lane(vec![point(0, 0.0)])).is_err(), "twice");
        let draw = |editor: &mut Editor, start, end, points: &[Point]| {
            let points = points.to_vec();
            editor.edit(Edit::DrawLane {
                lane: id,
                start,
                end,
                points,
            })
        };
        // The last is moved to the middle, past nothing.
        draw(&mut editor, 480, 960, &[point(480, 0.5)]).unwrap();
        // A jump after it, and then the first is taken away.
        draw(&mut editor, 700, 700, &[point(700, 0.6), point(700, 0.1)]).unwrap();
        draw(&mut editor, 0, 0, &[]).unwrap();
        assert_eq!(drawn(&editor), [(480, 0.5), (700, 0.6), (700, 0.1)]);
        assert!(draw(&mut editor, 0, 10, &[point(11, 0.5)]).is_err());
        assert_eq!(editor.undo().lanes, [1]);
        editor.undo();
        assert_eq!(drawn(&editor), [(0, 0.0), (480, 0.5)]);
        // One with nothing left is gone, and comes back whole.
        draw(&mut editor, 0, 9999, &[]).unwrap();
        assert!(editor.song().tracks[0].lanes.is_empty());
        editor.undo();
        assert_eq!(editor.song().tracks[0].lanes[0].id, id);
        assert_eq!(drawn(&editor), [(0, 0.0), (480, 0.5)]);
    }

    #[test]
    fn the_tempo_changes_along_the_song() {
        let mut editor = editor();
        let tempos = |editor: &Editor| -> Vec<_> {
            let tempos = editor.song().tempo.iter();
            tempos.map(|t| (t.at, t.bpm)).collect()
        };
        for (at, bpm) in [(3840, 90.0), (0, 100.0), (1920, 5000.0), (3840, 80.0)] {
            editor.edit(Edit::SetTempo { at, bpm }).unwrap();
        }
        let all = [(0, 100.0), (1920, FASTEST), (3840, 80.0)];
        assert_eq!(tempos(&editor), all);
        // Onto another, which it takes the place of.
        let onto = Edit::MoveTempo {
            from: 1920,
            to: 3840,
        };
        editor.edit(onto).unwrap();
        assert_eq!(tempos(&editor), [(0, 100.0), (3840, FASTEST)]);
        editor.undo();
        assert_eq!(tempos(&editor), all);
        editor.edit(Edit::RemoveTempo { at: 1920 }).unwrap();
        assert_eq!(tempos(&editor), [(0, 100.0), (3840, 80.0)]);
    }

    #[test]
    fn a_wrong_edit_changes_nothing() {
        let mut editor = editor();
        let ids = add(&mut editor, &[new(0, 960, 60)]);
        let before = editor.song().clone();
        let mut gone = notes(&editor)[0];
        gone.id = 999;
        for edit in [
            Edit::AddNotes {
                clip: 77,
                notes: vec![new(0, 1, 60)],
            },
            Edit::AddNotes {
                clip: CLIP,
                notes: vec![new(0, 1, 60), new(0, 0, 60)],
            },
            Edit::AddNotes {
                clip: CLIP,
                notes: vec![new(4 * 3840, 10, 60)],
            },
            Edit::ChangeNotes {
                clip: CLIP,
                notes: vec![gone],
            },
            Edit::RemoveNotes {
                clip: CLIP,
                ids: vec![ids[0], 999],
            },
            Edit::SetTempo {
                at: 0,
                bpm: f64::NAN,
            },
            Edit::MoveTempo { from: 0, to: 9 },
            Edit::MoveTempo { from: 5, to: 9 },
            Edit::RemoveTempo { at: 0 },
            lane(vec![]),
            lane(vec![point(0, f32::NAN)]),
            lane(vec![point(9, 0.5), point(0, 0.5)]),
            lane(vec![point(LONGEST + 1, 0.5)]),
            Edit::AddLane {
                track: 1,
                target: Target::Unknown(serde_json::json!({ "kind": "x" })),
                points: vec![point(0, 0.5)],
            },
            Edit::RemoveLane { lane: 1 },
            Edit::DrawLane {
                lane: 1,
                start: 0,
                end: 9,
                points: vec![],
            },
            Edit::Loop {
                start: 10,
                end: 5,
                on: true,
            },
            Edit::Patch {
                track: 9,
                patch: "a".into(),
                pad: None,
            },
            Edit::AddTrack {
                after: Some(9),
                pads: None,
            },
            Edit::RemoveTrack { track: 9 },
            Edit::MoveTrack { track: 9, to: 0 },
            Edit::SetTrack {
                track: 1,
                settings: Settings {
                    pan: f32::NAN,
                    ..settings(&before.tracks[0])
                },
            },
        ] {
            assert!(editor.edit(edit.clone()).is_err(), "{edit:?}");
            assert_eq!(*editor.song(), before, "{edit:?}");
        }
    }

    #[test]
    fn any_edits_can_be_undone_and_done_again() {
        let mut state = 3u32;
        let mut dice = |n: u32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) % n
        };
        for _ in 0..200 {
            let mut editor = editor();
            // The song after each step. IDs are never used again, so those move on.
            let same = |editor: &Editor| Song {
                next_id: 0,
                ..editor.song().clone()
            };
            let mut songs = vec![same(&editor)];
            for _ in 0..30 {
                let here = notes(&editor);
                let some: Vec<Note> = here.iter().filter(|_| dice(3) == 0).copied().collect();
                // The track with the clip stays; any other can go.
                let tracks = &editor.song().tracks;
                let any = tracks[dice(tracks.len() as u32) as usize].clone();
                let lanes: Vec<Id> = any.lanes.iter().map(|l| l.id).collect();
                let edit = match dice(18) {
                    10 | 11 if lanes.is_empty() => Edit::AddLane {
                        track: any.id,
                        target: Target::Param {
                            param: format!("p{}", dice(2)),
                        },
                        points: vec![point(dice(9), 0.5), point(9, 0.25)],
                    },
                    10 | 11 => {
                        let start = dice(12);
                        let end = start + dice(6);
                        Edit::DrawLane {
                            lane: lanes[0],
                            start,
                            end,
                            points: (0..dice(3)).map(|i| point(end, i as f32 / 4.0)).collect(),
                        }
                    }
                    12 if !lanes.is_empty() => Edit::RemoveLane { lane: lanes[0] },
                    14 => Edit::AddEffect {
                        track: any.id,
                        effect: "eq".into(),
                        params: BTreeMap::from([("gain".into(), dice(9) as f32)]),
                        at: (dice(2) == 0).then_some(dice(3)),
                    },
                    15.. if any.effects.is_empty() => continue,
                    15 => Edit::SetEffect {
                        effect: any.effects[0].id,
                        on: Some(dice(2) == 0),
                        params: BTreeMap::from([("gain".into(), dice(9) as f32)]),
                    },
                    16 if dice(2) == 0 => Edit::RemoveEffect {
                        effect: any.effects[0].id,
                    },
                    16 => Edit::MoveEffect {
                        effect: any.effects[0].id,
                        to: dice(3),
                    },
                    17 => {
                        let target = Target::Effect {
                            effect: any.effects[0].id,
                            param: "gain".into(),
                        };
                        if any.lanes.iter().any(|l| l.target == target) {
                            continue;
                        }
                        Edit::AddLane {
                            track: any.id,
                            target,
                            points: vec![point(dice(9), 0.5)],
                        }
                    }
                    13 => Edit::SetTempo {
                        at: dice(5),
                        bpm: f64::from(20 + dice(200)),
                    },
                    6 => Edit::AddTrack {
                        after: (dice(2) == 0).then_some(any.id),
                        pads: None,
                    },
                    7 if any.id != 1 => Edit::RemoveTrack { track: any.id },
                    8 => Edit::MoveTrack {
                        track: any.id,
                        to: dice(5),
                    },
                    9 => Edit::SetTrack {
                        track: any.id,
                        settings: Settings {
                            name: format!("Name {}", dice(3)),
                            gain_db: dice(100) as f32 - 80.0,
                            mute: dice(2) == 0,
                            frozen: dice(2) == 0,
                            ..settings(&any)
                        },
                    },
                    0..=2 => Edit::AddNotes {
                        clip: CLIP,
                        notes: (0..=dice(3))
                            .map(|_| new(dice(60) * 240, 1 + dice(2000), 60 + dice(3) as u8))
                            .collect(),
                    },
                    3 => Edit::ChangeNotes {
                        clip: CLIP,
                        notes: some
                            .iter()
                            .map(|n| Note {
                                at: dice(60) * 240,
                                note: 60 + dice(3) as u8,
                                ..*n
                            })
                            .collect(),
                    },
                    4 => Edit::RemoveNotes {
                        clip: CLIP,
                        ids: some.iter().map(|n| n.id).collect(),
                    },
                    _ => Edit::SetTempo {
                        at: 0,
                        bpm: f64::from(20 + dice(200)),
                    },
                };
                editor.edit(edit).unwrap();
                // Still a song by its own rules.
                let mut settled = editor.song().clone();
                assert!(settled.settle().unwrap().is_empty());
                assert_eq!(settled, *editor.song());
                if songs.last() != Some(&same(&editor)) {
                    songs.push(same(&editor));
                }
            }
            for song in songs.iter().rev().skip(1) {
                editor.undo();
                assert_eq!(same(&editor), *song);
            }
            assert!(!editor.can_undo());
            for song in songs.iter().skip(1) {
                editor.redo();
                assert_eq!(same(&editor), *song);
            }
            assert!(!editor.can_redo());
        }
    }

    #[test]
    fn a_new_edit_forgets_what_was_undone_and_no_change_is_no_step() {
        let mut editor = editor();
        let tempo = |bpm| Edit::SetTempo { at: 0, bpm };
        editor.edit(tempo(90.0)).unwrap();
        editor.undo();
        let before = editor.song().tempo[0].bpm;
        editor.edit(tempo(before)).unwrap();
        assert!(!editor.can_undo() && editor.can_redo());
        add(&mut editor, &[new(0, 10, 60)]);
        assert!(editor.can_undo() && !editor.can_redo());
    }

    #[test]
    fn the_loop_follows_the_end_of_the_song_until_someone_sets_it() {
        let mut editor = editor();
        let cycle = |editor: &Editor| editor.song().cycle.map(|c| (c.start, c.end));
        let copy = |at| Edit::CopyClips {
            clips: vec![Place {
                clip: CLIP,
                track: 1,
                at,
            }],
        };
        let whole = editor.song().tracks[0].clips[0].length;
        editor.edit(copy(whole)).unwrap();
        assert_eq!(cycle(&editor), Some((0, 2 * whole)));
        // One step with what made the song longer.
        editor.undo();
        assert_eq!(cycle(&editor), Some((0, whole)));
        assert!(!editor.can_undo());
        editor.redo();
        assert_eq!(cycle(&editor), Some((0, 2 * whole)));
        let part = Edit::Loop {
            start: 0,
            end: whole,
            on: true,
        };
        editor.edit(part).unwrap();
        editor.edit(copy(2 * whole)).unwrap();
        assert_eq!(cycle(&editor), Some((0, whole)));
    }

    #[test]
    fn a_new_drum_clip_repeats_one_bar() {
        let mut editor = editor();
        let pads = Some(Vec::new());
        editor.edit(Edit::AddTrack { after: None, pads }).unwrap();
        let clip = &editor.song().tracks[1].clips[0];
        let Content::Notes(pattern) = &clip.content else {
            unreachable!()
        };
        assert_eq!((clip.length, pattern.cycle), (4 * 3840, 3840));
    }

    #[test]
    fn joined_edits_are_undone_and_done_again_as_one() {
        let mut editor = editor();
        let add = |at| Edit::AddNotes {
            clip: CLIP,
            notes: vec![new(at, 100, 60)],
        };
        // Nothing to join yet, so it is a step of its own.
        editor.join(add(0)).unwrap();
        editor.edit(add(200)).unwrap();
        editor.join(add(400)).unwrap();
        editor.join(add(600)).unwrap();
        editor.undo();
        assert_eq!(places(&editor), [(0, 100, 60)]);
        editor.redo();
        assert_eq!(places(&editor).len(), 4);
        editor.undo();
        editor.undo();
        assert!(places(&editor).is_empty() && !editor.can_undo());
        editor.redo();
        assert_eq!(places(&editor).len(), 1);
        // A long step leaves the history whole or not at all.
        for i in 0..2 * STEPS as u32 {
            editor.join(add(i * 5)).unwrap();
        }
        while editor.can_undo() {
            editor.undo();
        }
    }

    #[test]
    fn a_track_comes_back_with_the_sound_it_had_last() {
        let mut editor = editor();
        let patch = |track, patch: &str| Edit::Patch {
            track,
            patch: patch.into(),
            pad: None,
        };
        let sound = |editor: &Editor, at: usize| match &editor.song().tracks[at].instrument {
            Instrument::Tern { patch, .. } => patch.clone(),
            _ => unreachable!(),
        };
        let id = editor
            .edit(Edit::AddTrack {
                after: None,
                pads: None,
            })
            .unwrap()
            .ids[0];
        editor.edit(patch(id, "mine")).unwrap();
        editor.undo();
        assert_eq!(editor.redo().tracks, [id]);
        assert_eq!(sound(&editor, 1), "mine");
        editor.edit(Edit::RemoveTrack { track: id }).unwrap();
        // The last edit to its sound can arrive when it has gone.
        editor.edit(patch(id, "newer")).unwrap();
        editor.undo();
        assert_eq!(sound(&editor, 1), "newer");
        assert_eq!(sound(&editor, 0), "factory/Rubber Band");
    }

    #[test]
    fn a_track_turns_between_variations_of_its_sound() {
        let mut editor = editor();
        let of = |name: &str, patch: &str| Variant {
            name: name.into(),
            patch: patch.into(),
            preset: "Glass Bell".into(),
        };
        let turn = |patch: &str, variants: &[Variant]| Edit::Variants {
            track: 1,
            patch: patch.into(),
            variants: variants.to_vec(),
        };
        let sound = |editor: &Editor| match &editor.song().tracks[0].instrument {
            Instrument::Tern { patch, preset } => (patch.clone(), preset.clone()),
            Instrument::Drums { .. } | Instrument::Unknown(_) => unreachable!(),
        };
        let is = |patch: &str, preset: &str| (patch.to_owned(), preset.to_owned());
        let call = |name: &str| Edit::Preset {
            track: 1,
            name: name.into(),
            pad: None,
        };
        let play = |patch: &str| Edit::Patch {
            track: 1,
            patch: patch.into(),
            pad: None,
        };
        editor.edit(play("a")).unwrap();
        editor.edit(call("Glass Bell")).unwrap();
        let both = [of("A", "a"), of("B", "b")];
        let file = serde_json::to_string(editor.song()).unwrap();
        assert_eq!(editor.edit(turn("b", &both)).unwrap().sounds, [1]);
        assert_eq!(editor.next(), (1, 0));
        editor.edit(call("Tuned")).unwrap();
        assert_eq!(sound(&editor), is("b", "Tuned"));
        // The one in use is all that a file has.
        let turned = serde_json::to_string(editor.song()).unwrap();
        let back = turned.replace("Tuned", "Glass Bell");
        assert_eq!(back.replace("\"b\"", "\"a\""), file);

        assert_eq!(editor.edit(turn("a", &both)).unwrap().sounds, [1]);
        assert_eq!(sound(&editor), is("a", "Glass Bell"));
        assert_eq!(editor.variants(1)[1].preset, "Tuned");
        // To where it is already is no step.
        let same = turn("a", &editor.variants(1));
        assert!(editor.edit(same).unwrap().sounds.is_empty());
        assert_eq!(editor.undo().sounds, [1]);
        assert_eq!(sound(&editor), is("b", "Tuned"));
        assert_eq!(editor.redo().sounds, [1]);

        // Dropping the others turns to nothing, and can be undone.
        let done = editor.edit(turn("a", &both[..1])).unwrap();
        assert!(done.sounds.is_empty());
        assert_eq!(editor.variants(1).len(), 1);
        editor.undo();
        assert_eq!(editor.variants(1).len(), 2);

        // They are there when the track is brought back, and when the song is opened again.
        editor.edit(Edit::RemoveTrack { track: 1 }).unwrap();
        assert!(editor.all_variants().is_empty());
        editor.undo();
        let kept = editor.all_variants();
        assert_eq!(kept[&1].len(), 2);
        let mut again = Editor::new(editor.song().clone());
        again.recall(kept.clone());
        assert_eq!(again.all_variants(), kept);
        let mut other = Editor::new(Song::start());
        other.recall(kept);
        assert!(other.all_variants().is_empty());

        let many: Vec<Variant> = (0..9).map(|i| of(&i.to_string(), &i.to_string())).collect();
        for (patch, variants) in [
            ("c", &both[..]),
            ("a", &[of("A", "a"), of("a", "b")]),
            ("a", &[of("A", "a"), of("B", "a")]),
            ("a", &[of(" ", "a")]),
            ("0", &many),
            ("a", &[]),
        ] {
            assert!(editor.edit(turn(patch, variants)).is_err());
        }
        assert!(editor.edit(play("c")).is_err());
        while editor.can_undo() {
            editor.undo();
        }
        let left = (sound(&editor).0, editor.variants(1).len());
        assert_eq!(left, ("a".to_owned(), 0));
    }

    #[test]
    fn a_slider_is_one_step() {
        let mut editor = editor();
        let gain = |editor: &Editor| editor.song().tracks[0].gain_db;
        let to = |editor: &Editor, gain_db| Edit::SetTrack {
            track: 1,
            settings: Settings {
                gain_db,
                ..settings(&editor.song().tracks[0])
            },
        };
        add(&mut editor, &[new(0, 10, 60)]);
        let edit = to(&editor, -1.0);
        editor.edit(edit).unwrap();
        for i in 0..2 * STEPS {
            let edit = to(&editor, -2.0 - i as f32 / 100.0);
            editor.join(edit).unwrap();
        }
        let edit = to(&editor, 99.0);
        editor.join(edit).unwrap();
        assert_eq!(gain(&editor), LOUDEST);
        editor.undo();
        assert_eq!((gain(&editor), places(&editor).len()), (0.0, 1));
        editor.redo();
        assert_eq!(gain(&editor), LOUDEST);
    }

    #[test]
    fn a_track_goes_by_its_preset_until_it_is_named() {
        let mut editor = Editor::new(Song::start());
        let titles = |editor: &Editor| editor.song().titles();
        let preset = |track, name: &str| Edit::Preset {
            track,
            name: name.into(),
            pad: None,
        };
        let name = |editor: &Editor, at: usize, name: &str| Edit::SetTrack {
            track: editor.song().tracks[at].id,
            settings: Settings {
                name: name.into(),
                ..settings(&editor.song().tracks[at])
            },
        };
        let two = editor
            .edit(Edit::AddTrack {
                after: None,
                pads: None,
            })
            .unwrap()
            .ids[0];
        let three = editor
            .edit(Edit::AddTrack {
                after: Some(1),
                pads: None,
            })
            .unwrap()
            .ids[0];
        let numbered = ["Rubber Band", "Rubber Band 3", "Rubber Band 2"];
        assert_eq!(titles(&editor), numbered);
        // The numbers go with the tracks.
        editor.edit(Edit::MoveTrack { track: 1, to: 2 }).unwrap();
        assert_eq!(
            titles(&editor),
            ["Rubber Band 3", "Rubber Band 2", "Rubber Band"]
        );
        editor.undo();

        editor.edit(preset(three, " Glass Bell ")).unwrap();
        assert_eq!(
            titles(&editor),
            ["Rubber Band", "Glass Bell", "Rubber Band 2"]
        );
        // One with a name keeps it, and nobody else gets it.
        let edit = name(&editor, 1, "Rubber Band 2");
        editor.edit(edit).unwrap();
        editor.edit(preset(three, "Init")).unwrap();
        let named = ["Rubber Band", "Rubber Band 2", "Rubber Band 3"];
        assert_eq!(titles(&editor), named);
        // Without it, it goes by the preset it has now.
        editor.undo();
        assert_eq!(titles(&editor), ["Rubber Band", "Init", "Rubber Band 2"]);
        editor.redo();
        let edit = name(&editor, 1, " ");
        editor.edit(edit).unwrap();
        assert_eq!(titles(&editor)[1], "Init");

        // It outlasts the file, and a removal.
        editor.edit(Edit::RemoveTrack { track: two }).unwrap();
        editor.edit(preset(two, "Late")).unwrap();
        editor.undo();
        let file = File {
            song: editor.song().clone(),
            patches: Default::default(),
        };
        let (again, _) = File::parse(&file.to_json()).unwrap();
        assert_eq!(again.song.titles(), ["Rubber Band", "Init", "Late"]);
        assert!(editor.edit(preset(99, "None")).is_err());
    }

    #[test]
    fn the_song_to_start_with_is_a_good_one() {
        let file = File {
            song: Song::start(),
            patches: Default::default(),
        };
        let (again, warnings) = File::parse(&file.to_json()).unwrap();
        assert_eq!((again, warnings.len()), (file, 0));
        assert!(compile(&Song::start().tracks[0]).is_empty());
    }
}
