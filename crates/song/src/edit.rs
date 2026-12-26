//! Changing a song, and undoing it. What is kept for undo is only what an edit took out and put
//! in, so its size depends on the edit and not on the song.

use std::collections::{HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::document::{
    Clip, Content, Cycle, FASTEST, Id, Instrument, LONGEST, Note, Pattern, SHORTEST_LOOP, SLOWEST,
    Song,
};

/// The most steps kept for undo.
const STEPS: usize = 500;

/// A note that has no ID yet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct NewNote {
    pub at: u32,
    pub length: u32,
    pub note: u8,
    pub velocity: f32,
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
    #[serde(rename = "tempo")]
    Tempo { bpm: f64 },
    /// The part that repeats.
    #[serde(rename = "loop")]
    Loop { start: u32, end: u32, on: bool },
    /// Which stored patch a track plays. Not a step to undo: the synth has an undo of its own.
    #[serde(rename = "track.patch")]
    Patch { track: Id, patch: String },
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
    Tempo {
        from: f64,
        to: f64,
    },
    Loop {
        from: Option<Cycle>,
        to: Option<Cycle>,
    },
}

impl Change {
    fn is_empty(&self) -> bool {
        match self {
            Self::Notes { out, put, .. } => out.is_empty() && put.is_empty(),
            Self::Tempo { from, to } => from == to,
            Self::Loop { from, to } => from == to,
        }
    }

    fn reversed(self) -> Self {
        match self {
            Self::Notes { clip, out, put } => Self::Notes {
                clip,
                out: put,
                put: out,
            },
            Self::Tempo { from, to } => Self::Tempo { from: to, to: from },
            Self::Loop { from, to } => Self::Loop { from: to, to: from },
        }
    }
}

/// A change, and whether undoing it also undoes the one before.
struct Step {
    change: Change,
    joined: bool,
}

/// What the page needs to know after an edit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Done {
    /// The notes it made, in the order they were asked for.
    pub ids: Vec<Id>,
    /// The tracks whose notes are different now.
    pub tracks: Vec<Id>,
}

/// A song being worked on. It always keeps the rules a song read from a file does.
pub struct Editor {
    song: Song,
    done: VecDeque<Step>,
    undone: Vec<Step>,
}

fn check(note: &Note, pattern: &Pattern) -> Result<(), String> {
    let sound = note.velocity > 0.0 && note.velocity <= 1.0;
    if note.note > 127 || note.length == 0 || note.end() > LONGEST || !sound {
        return Err("that is not a note".into());
    }
    if note.at >= pattern.cycle {
        return Err("the note is past the end of its clip".into());
    }
    Ok(())
}

impl Editor {
    /// `song` must be settled, as one read by `File::parse` is.
    pub fn new(song: Song) -> Self {
        Self {
            song,
            done: VecDeque::new(),
            undone: Vec::new(),
        }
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
            Edit::Tempo { bpm } => {
                if !bpm.is_finite() {
                    return Err("the tempo is not a number".into());
                }
                Change::Tempo {
                    from: self.song.tempo[0].bpm,
                    to: bpm.clamp(SLOWEST, FASTEST),
                }
            }
            Edit::Loop { start, end, on } => {
                if end > LONGEST || end.saturating_sub(start) < SHORTEST_LOOP {
                    return Err("the loop must end after it starts".into());
                }
                Change::Loop {
                    from: self.song.cycle,
                    to: Some(Cycle { start, end, on }),
                }
            }
            Edit::Patch { track, patch } => {
                let track = self.song.tracks.iter_mut().find(|t| t.id == track);
                let Some(Instrument::Tern { patch: key }) = track.map(|t| &mut t.instrument) else {
                    return Err("there is no such synth".into());
                };
                *key = patch;
                return Ok(Done::default());
            }
        };
        let mut done = Done {
            ids,
            tracks: Vec::new(),
        };
        if !change.is_empty() {
            done.tracks = self.apply(&change);
            self.undone.clear();
            if self.done.len() == STEPS {
                self.done.pop_front();
                // Not the end of a step without its beginning.
                while self.done.front().is_some_and(|s| s.joined) {
                    self.done.pop_front();
                }
            }
            let joined = joined && !self.done.is_empty();
            self.done.push_back(Step { change, joined });
        }
        Ok(done)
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

    /// Returns the tracks whose notes it changed.
    fn apply(&mut self, change: &Change) -> Vec<Id> {
        match change {
            Change::Notes { clip, out, put } => {
                let Some((track, pattern)) = self.pattern(*clip) else {
                    return Vec::new();
                };
                let out: HashSet<Id> = out.iter().map(|n| n.id).collect();
                pattern.notes.retain(|n| !out.contains(&n.id));
                pattern.notes.extend(put);
                pattern.settle();
                return vec![track];
            }
            Change::Tempo { to, .. } => self.song.tempo[0].bpm = *to,
            Change::Loop { to, .. } => self.song.cycle = *to,
        }
        Vec::new()
    }

    /// Does nothing if there is nothing to undo.
    pub fn undo(&mut self) -> Done {
        let mut tracks = Vec::new();
        while let Some(step) = self.done.pop_back() {
            tracks.extend(self.apply(&step.change.clone().reversed()));
            let more = step.joined;
            self.undone.push(step);
            if !more {
                break;
            }
        }
        Self::changed(tracks)
    }

    pub fn redo(&mut self) -> Done {
        let mut tracks = Vec::new();
        while let Some(step) = self.undone.pop() {
            tracks.extend(self.apply(&step.change));
            self.done.push_back(step);
            if !self.undone.last().is_some_and(|s| s.joined) {
                break;
            }
        }
        Self::changed(tracks)
    }

    fn changed(mut tracks: Vec<Id>) -> Done {
        tracks.sort_unstable();
        tracks.dedup();
        Done {
            ids: Vec::new(),
            tracks,
        }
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
            Edit::Tempo { bpm: f64::NAN },
            Edit::Loop {
                start: 10,
                end: 5,
                on: true,
            },
            Edit::Patch {
                track: 9,
                patch: "a".into(),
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
                let edit = match dice(6) {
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
                    _ => Edit::Tempo {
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
        editor.edit(Edit::Tempo { bpm: 90.0 }).unwrap();
        editor.undo();
        let tempo = editor.song().tempo[0].bpm;
        editor.edit(Edit::Tempo { bpm: tempo }).unwrap();
        assert!(!editor.can_undo() && editor.can_redo());
        add(&mut editor, &[new(0, 10, 60)]);
        assert!(editor.can_undo() && !editor.can_redo());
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
