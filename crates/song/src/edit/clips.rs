//! Edits to clips. A clip put on top of others cuts away what is under it, as in Live, so clips in
//! one track never overlap.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{Change, Editor, NewNote, check};
use crate::document::{MOST_SWING, STRAIGHT, is_straight, straight};
use crate::{
    compile::MOST_NOTES,
    document::{Clip, Content, Id, LONGEST, Note, Pattern, SHORTEST_LOOP, Track},
};

const NO_IDS: &str = "the song has run out of IDs";
const NO_CLIP: &str = "there is no such clip";
const UNREADABLE: &str = "that clip needs a newer version of Tern";

/// A clip that has no ID yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct NewClip {
    pub track: Id,
    pub at: u32,
    pub length: u32,
    /// How much of its notes repeats.
    #[serde(rename = "loop")]
    pub cycle: u32,
    /// Where in that it begins.
    pub offset: u32,
    /// As a clip's.
    #[serde(default = "straight", skip_serializing_if = "is_straight")]
    pub swing: u8,
    pub notes: Vec<NewNote>,
}

/// Where a clip is to go.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct Place {
    pub clip: Id,
    pub track: Id,
    pub at: u32,
}

/// Where a clip is to begin and how long it is to be. What it plays stays where it is in the song.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct Span {
    pub clip: Id,
    pub at: u32,
    pub length: u32,
}

/// All of a clip but its notes, which moving and resizing leave alone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Frame {
    clip: Id,
    track: Id,
    at: u32,
    length: u32,
    /// Both 0 where this version cannot read the clip.
    cycle: u32,
    offset: u32,
}

impl Frame {
    fn of(track: Id, clip: &Clip) -> Self {
        let (cycle, offset) = match &clip.content {
            Content::Notes(pattern) => (pattern.cycle, pattern.offset),
            Content::Unknown(_) => (0, 0),
        };
        Self {
            clip: clip.id,
            track,
            at: clip.at,
            length: clip.length,
            cycle,
            offset,
        }
    }

    /// With other ends, and the notes where they were in the song.
    fn trimmed(self, at: u32, length: u32) -> Result<Self, String> {
        let mut offset = self.offset;
        if at != self.at {
            if self.cycle == 0 {
                return Err(UNREADABLE.into());
            }
            let from = i64::from(self.offset) + i64::from(at) - i64::from(self.at);
            offset = from.rem_euclid(i64::from(self.cycle)) as u32;
        }
        Ok(Self {
            at,
            length,
            offset,
            ..self
        })
    }

    fn put_on(&self, clip: &mut Clip) {
        (clip.at, clip.length) = (self.at, self.length);
        if let Content::Notes(pattern) = &mut clip.content {
            (pattern.cycle, pattern.offset) = (self.cycle, self.offset);
        }
    }
}

/// What an edit does to clips.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Clips {
    /// Taken out of their tracks and put in them.
    out: Vec<(Id, Clip)>,
    put: Vec<(Id, Clip)>,
    /// Those that stay, before and after.
    set: Vec<(Frame, Frame)>,
}

impl Clips {
    pub(super) fn is_empty(&self) -> bool {
        self.out.is_empty() && self.put.is_empty() && self.set.is_empty()
    }

    pub(super) fn reversed(self) -> Self {
        Self {
            out: self.put,
            put: self.out,
            set: self.set.into_iter().map(|(a, b)| (b, a)).collect(),
        }
    }

    /// Returns the tracks it changed.
    pub(super) fn apply(&self, tracks: &mut [Track]) -> Vec<Id> {
        let mut changed: Vec<Id> = self.out.iter().chain(&self.put).map(|c| c.0).collect();
        changed.extend(self.set.iter().flat_map(|(a, b)| [a.track, b.track]));
        changed.sort_unstable();
        changed.dedup();

        let out: HashSet<Id> = self.out.iter().map(|(_, c)| c.id).collect();
        let set: HashMap<Id, &Frame> = self.set.iter().map(|(_, to)| (to.clip, to)).collect();
        let mut arriving = self.put.clone();
        let mut each = |act: &mut dyn FnMut(&mut Track)| {
            let some = tracks.iter_mut().filter(|t| changed.contains(&t.id));
            some.for_each(act);
        };
        each(&mut |track| {
            for mut clip in std::mem::take(&mut track.clips) {
                let to = set.get(&clip.id);
                if let Some(frame) = to {
                    frame.put_on(&mut clip);
                }
                if out.contains(&clip.id) {
                    continue;
                }
                match to {
                    Some(to) if to.track != track.id => arriving.push((to.track, clip)),
                    _ => track.clips.push(clip),
                }
            }
        });
        each(&mut |track| {
            let mine = arriving.extract_if(.., |(to, _)| *to == track.id);
            track.clips.extend(mine.map(|(_, clip)| clip));
            track.clips.sort_by_key(|c| (c.at, c.id));
        });
        changed
    }
}

/// Hands out IDs, which are the song's only once the whole edit is known to work.
struct Ids(Id);

impl Ids {
    fn next(&mut self) -> Result<Id, String> {
        let id = self.0;
        self.0 = id.checked_add(1).ok_or(NO_IDS)?;
        Ok(id)
    }

    /// A copy of a clip that shares nothing with it.
    fn copy(&mut self, clip: &Clip, frame: Frame) -> Result<Clip, String> {
        let mut made = clip.clone();
        frame.put_on(&mut made);
        made.id = self.next()?;
        let Content::Notes(pattern) = &mut made.content else {
            return Err(UNREADABLE.into());
        };
        for note in &mut pattern.notes {
            note.id = self.next()?;
        }
        Ok(made)
    }
}

fn check_span(at: u32, length: u32) -> Result<(), String> {
    if length == 0 || at.checked_add(length).is_none_or(|end| end > LONGEST) {
        return Err("the clip would be empty or too long".into());
    }
    Ok(())
}

fn check_loop(cycle: u32) -> Result<(), String> {
    if !(SHORTEST_LOOP..=LONGEST).contains(&cycle) {
        return Err("the clip's loop is too short or too long".into());
    }
    Ok(())
}

impl Editor {
    fn find(&self, id: Id) -> Result<(Id, &Clip), String> {
        let mut tracks = self.song.tracks.iter();
        let found = tracks.find_map(|t| Some((t.id, t.clips.iter().find(|c| c.id == id)?)));
        found.ok_or_else(|| NO_CLIP.into())
    }

    fn frame(&self, id: Id) -> Result<Frame, String> {
        self.find(id).map(|(track, clip)| Frame::of(track, clip))
    }

    /// Works out what it takes to put `held` where they say and `new` in their tracks. What was
    /// there gives way: it is cut short, cut in two, or taken out.
    fn land(
        &mut self,
        held: &[Frame],
        new: Vec<(Id, Clip)>,
        mut ids: Ids,
    ) -> Result<Change, String> {
        let mut spans: HashMap<Id, Vec<(u32, u32)>> = HashMap::new();
        let landing = held.iter().map(|f| (f.track, f.at, f.length));
        for (track, at, length) in landing.chain(new.iter().map(|(t, c)| (*t, c.at, c.length))) {
            check_span(at, length)?;
            self.place(track)?;
            spans.entry(track).or_default().push((at, at + length));
        }
        for spans in spans.values_mut() {
            spans.sort_unstable();
            if spans.array_windows().any(|[a, b]| a.1 > b.0) {
                return Err("the clips would be on top of each other".into());
            }
        }

        let mut change = Clips::default();
        let mut moved = HashSet::new();
        for to in held {
            if !moved.insert(to.clip) {
                return Err("a clip cannot be in two places".into());
            }
            let from = self.frame(to.clip)?;
            if from != *to {
                change.set.push((from, *to));
            }
        }
        for track in &self.song.tracks {
            let Some(spans) = spans.get(&track.id) else {
                continue;
            };
            for clip in track.clips.iter().filter(|c| !moved.contains(&c.id)) {
                let mut left = Vec::new();
                let mut from = clip.at;
                let first = spans.partition_point(|s| s.1 <= clip.at);
                for &(start, end) in spans[first..].iter().take_while(|s| s.0 < clip.end()) {
                    if start > from {
                        left.push((from, start));
                    }
                    from = end;
                }
                if from == clip.at {
                    continue;
                }
                if from < clip.end() {
                    left.push((from, clip.end()));
                }
                let whole = Frame::of(track.id, clip);
                let mut left = left.into_iter();
                match left.next() {
                    Some((at, end)) => change.set.push((whole, whole.trimmed(at, end - at)?)),
                    None => change.out.push((track.id, clip.clone())),
                }
                for (at, end) in left {
                    let piece = ids.copy(clip, whole.trimmed(at, end - at)?)?;
                    change.put.push((track.id, piece));
                }
            }
        }
        change.put.extend(new);
        self.song.next_id = ids.0;
        Ok(Change::Clips(change))
    }

    /// Returns the change, and the IDs of the clips asked for.
    pub(super) fn add_clips(&mut self, clips: Vec<NewClip>) -> Result<(Change, Vec<Id>), String> {
        let mut ids = Ids(self.song.next_id);
        let mut new = Vec::new();
        for clip in clips {
            check_loop(clip.cycle)?;
            if !(STRAIGHT..=MOST_SWING).contains(&clip.swing) {
                return Err("that is not a swing".into());
            }
            if clip.offset >= clip.cycle {
                return Err("the clip begins outside its loop".into());
            }
            let id = ids.next()?;
            let mut pattern = Pattern {
                cycle: clip.cycle,
                offset: clip.offset,
                swing: clip.swing,
                notes: Vec::with_capacity(clip.notes.len()),
            };
            for note in clip.notes {
                let note = Note {
                    id: ids.next()?,
                    at: note.at,
                    length: note.length,
                    note: note.note,
                    velocity: note.velocity,
                    pitch: note.pitch,
                    chance: note.chance,
                };
                check(&note, &pattern)?;
                pattern.notes.push(note);
            }
            pattern.settle();
            let made = Clip {
                id,
                at: clip.at,
                length: clip.length,
                content: Content::Notes(pattern),
            };
            new.push((clip.track, made));
        }
        let made = new.iter().map(|(_, c)| c.id).collect();
        Ok((self.land(&[], new, ids)?, made))
    }

    pub(super) fn copy_clips(&mut self, places: &[Place]) -> Result<(Change, Vec<Id>), String> {
        let mut ids = Ids(self.song.next_id);
        let mut new = Vec::new();
        for to in places {
            let (track, clip) = self.find(to.clip)?;
            let frame = Frame {
                at: to.at,
                ..Frame::of(track, clip)
            };
            new.push((to.track, ids.copy(clip, frame)?));
        }
        let made = new.iter().map(|(_, c)| c.id).collect();
        Ok((self.land(&[], new, ids)?, made))
    }

    pub(super) fn move_clips(&mut self, places: &[Place]) -> Result<Change, String> {
        let moved = places.iter().map(|to| {
            Ok(Frame {
                track: to.track,
                at: to.at,
                ..self.frame(to.clip)?
            })
        });
        let held = moved.collect::<Result<Vec<_>, String>>()?;
        self.land(&held, Vec::new(), Ids(self.song.next_id))
    }

    pub(super) fn trim_clips(&mut self, spans: &[Span]) -> Result<Change, String> {
        let trimmed = spans.iter().map(|to| {
            check_span(to.at, to.length)?;
            self.frame(to.clip)?.trimmed(to.at, to.length)
        });
        let held = trimmed.collect::<Result<Vec<_>, String>>()?;
        self.land(&held, Vec::new(), Ids(self.song.next_id))
    }

    /// Cuts those that `at` is inside in two. Returns the IDs of the second halves.
    pub(super) fn split_clips(
        &mut self,
        clips: &[Id],
        at: u32,
    ) -> Result<(Change, Vec<Id>), String> {
        let mut ids = Ids(self.song.next_id);
        let mut change = Clips::default();
        let mut made = Vec::new();
        let mut seen = HashSet::new();
        for id in clips.iter().filter(|id| seen.insert(**id)) {
            let (track, clip) = self.find(*id)?;
            if at <= clip.at || at >= clip.end() {
                continue;
            }
            let whole = Frame::of(track, clip);
            let half = ids.copy(clip, whole.trimmed(at, clip.end() - at)?)?;
            let first = whole.trimmed(clip.at, at - clip.at)?;
            change.set.push((whole, first));
            made.push(half.id);
            change.put.push((track, half));
        }
        self.song.next_id = ids.0;
        Ok((Change::Clips(change), made))
    }

    pub(super) fn remove_clips(&mut self, clips: &[Id]) -> Result<Change, String> {
        let mut seen = HashSet::new();
        let clips = clips.iter().filter(|id| seen.insert(**id));
        let gone = clips.map(|id| self.find(*id).map(|(track, clip)| (track, clip.clone())));
        Ok(Change::Clips(Clips {
            out: gone.collect::<Result<_, String>>()?,
            ..Default::default()
        }))
    }

    /// Changes how much of a clip repeats. One that played all of it grows with it, as far as the
    /// next clip, or what was made room for would not be heard. A shorter loop only hides the notes
    /// past it. `fill` copies what was heard into any new room.
    pub(super) fn loop_clip(&mut self, id: Id, cycle: u32, fill: bool) -> Result<Change, String> {
        check_loop(cycle)?;
        let (track, clip) = self.find(id)?;
        let Content::Notes(pattern) = &clip.content else {
            return Err(UNREADABLE.into());
        };
        let from = Frame::of(track, clip);
        let mut to = Frame {
            cycle,
            offset: from.offset % cycle,
            ..from
        };
        if from.offset == 0 && from.length >= from.cycle && cycle > from.length {
            let place = self.place(track)?;
            let mut later = self.song.tracks[place].clips.iter().map(|c| c.at);
            let next = later.find(|at| *at > clip.at).unwrap_or(LONGEST);
            to.length = cycle.min(next - clip.at);
        }
        if !fill || cycle <= from.cycle {
            return Ok(Change::Clips(Clips {
                set: Vec::from_iter((from != to).then_some((from, to))),
                ..Default::default()
            }));
        }

        // As they are heard: none past the loop, and none across its end.
        let mut heard = pattern.notes.clone();
        heard.retain(|n| n.at < from.cycle);
        for note in &mut heard {
            note.length = note.length.min(from.cycle - note.at);
        }
        let times = usize::try_from(cycle.div_ceil(from.cycle)).unwrap_or(usize::MAX);
        if heard.len().saturating_mul(times) > MOST_NOTES {
            return Err("that is too many notes for one clip".into());
        }
        let mut ids = Ids(self.song.next_id);
        let mut filled = heard.clone();
        if !heard.is_empty() {
            for start in (from.cycle..cycle).step_by(from.cycle as usize) {
                for note in heard.iter().take_while(|n| start + n.at < cycle) {
                    let id = ids.next()?;
                    let at = start + note.at;
                    filled.push(Note { id, at, ..*note });
                }
            }
        }
        let mut full = clip.clone();
        to.put_on(&mut full);
        if let Content::Notes(pattern) = &mut full.content {
            pattern.notes = filled;
            pattern.settle();
        }
        let out = vec![(track, clip.clone())];
        self.song.next_id = ids.0;
        Ok(Change::Clips(Clips {
            out,
            put: vec![(track, full)],
            set: Vec::new(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edit, Song, compile};

    const BAR: u32 = 3840;
    const TRACK: Id = 1;

    /// A clip with a note on every beat, each a step higher, so that it can be told what is heard.
    fn new(track: Id, at: u32, length: u32) -> NewClip {
        let notes = (0..4).map(|i| NewNote {
            at: i * 960,
            length: 480,
            note: 60 + i as u8,
            velocity: 0.5,
            pitch: 0,
            chance: 1.0,
        });
        NewClip {
            track,
            at,
            length,
            cycle: BAR,
            offset: 0,
            swing: STRAIGHT,
            notes: notes.collect(),
        }
    }

    fn add(editor: &mut Editor, clips: Vec<NewClip>) -> Vec<Id> {
        editor.edit(Edit::AddClips { clips }).unwrap().ids
    }

    /// A song with two tracks, and one clip of two bars at the second bar of the first. Returns its
    /// ID and the second track's.
    fn editor() -> (Editor, Id, Id) {
        let mut editor = Editor::new(Song::start());
        let other = editor
            .edit(Edit::AddTrack {
                after: None,
                pads: None,
            })
            .unwrap()
            .ids[0];
        let clips = vec![2, other + 1];
        editor.edit(Edit::RemoveClips { clips }).unwrap();
        let clip = add(&mut editor, vec![new(TRACK, BAR, 2 * BAR)])[0];
        (editor, clip, other)
    }

    fn track(editor: &Editor, id: Id) -> &Track {
        let mut tracks = editor.song().tracks.iter();
        tracks.find(|t| t.id == id).unwrap()
    }

    /// Each clip of a track as its start, length and offset.
    fn clips(editor: &Editor, id: Id) -> Vec<(u32, u32, u32)> {
        let frames = track(editor, id).clips.iter().map(|c| Frame::of(id, c));
        frames.map(|f| (f.at, f.length, f.offset)).collect()
    }

    /// The beat and pitch of each note that a track plays.
    fn heard(editor: &Editor, id: Id) -> Vec<(u32, u32)> {
        let played = compile(track(editor, id)).into_iter();
        played.map(|n| (n.at / 960, n.note)).collect()
    }

    fn place(clip: Id, track: Id, at: u32) -> Place {
        Place { clip, track, at }
    }

    fn shift(clip: Id, track: Id, at: u32) -> Edit {
        let clips = vec![place(clip, track, at)];
        Edit::MoveClips { clips }
    }

    #[test]
    fn a_clip_put_in_the_middle_of_another_cuts_it_in_two() {
        let (mut editor, _, other) = editor();
        let before = heard(&editor, TRACK);
        let small = add(&mut editor, vec![new(other, 0, 960)])[0];
        let done = editor.edit(shift(small, TRACK, BAR + 960)).unwrap();
        assert_eq!(done.tracks, [TRACK, other]);
        let pieces = [
            (BAR, 960, 0),
            (BAR + 960, 960, 0),
            (BAR + 1920, BAR + 1920, 1920),
        ];
        assert_eq!(clips(&editor, TRACK), pieces);
        // What is left plays when it did.
        let mut expected = before.clone();
        expected[1] = (5, 60);
        assert_eq!(heard(&editor, TRACK), expected);
        assert!(clips(&editor, other).is_empty());
        editor.undo();
        assert_eq!(heard(&editor, TRACK), before);
        assert_eq!(clips(&editor, other), [(0, 960, 0)]);
    }

    #[test]
    fn a_clip_covers_shortens_and_uncovers_others() {
        let (mut editor, clip, _) = editor();
        let more = [0, 3 * BAR, 6 * BAR].map(|at| new(TRACK, at, BAR));
        add(&mut editor, more.to_vec());
        editor.edit(shift(clip, TRACK, 960)).unwrap();
        let after = [
            (0, 960, 0),
            (960, 2 * BAR, 0),
            (3 * BAR, BAR, 0),
            (6 * BAR, BAR, 0),
        ];
        assert_eq!(clips(&editor, TRACK), after);
        // Where it was is empty then, and not cut by itself.
        editor.edit(shift(clip, TRACK, 2 * BAR + 960)).unwrap();
        let after = [(0, 960, 0), (2 * BAR + 960, 2 * BAR, 0), (6 * BAR, BAR, 0)];
        assert_eq!(clips(&editor, TRACK), after);
    }

    #[test]
    fn resizing_leaves_the_notes_where_they_are_in_the_song() {
        let (mut editor, clip, _) = editor();
        let mut trim = |at, length| {
            let clips = vec![Span { clip, at, length }];
            editor.edit(Edit::TrimClips { clips }).unwrap();
            heard(&editor, TRACK)
        };
        assert_eq!(trim(BAR + 1920, 1920), [(6, 62), (7, 63)]);
        let on = [(6, 62), (7, 63), (8, 60), (9, 61)];
        assert_eq!(trim(BAR + 1920, 3840), on);
        // Before where it began, it repeats backwards.
        assert_eq!(trim(BAR - 960, 1920), [(3, 63), (4, 60)]);
    }

    #[test]
    fn splitting_changes_nothing_that_is_heard() {
        let (mut editor, clip, _) = editor();
        let before = heard(&editor, TRACK);
        let split = |at| Edit::SplitClips {
            clips: vec![clip],
            at,
        };
        assert_eq!(editor.edit(split(BAR + 1920)).unwrap().ids.len(), 1);
        assert_eq!(heard(&editor, TRACK), before);
        let halves = [(BAR, 1920, 0), (BAR + 1920, BAR + 1920, 1920)];
        assert_eq!(clips(&editor, TRACK), halves);
        // Outside it there is nothing to do.
        assert!(editor.edit(split(0)).unwrap().tracks.is_empty());
    }

    #[test]
    fn copies_are_independent() {
        let (mut editor, clip, other) = editor();
        let to = vec![place(clip, other, 0), place(clip, TRACK, 2 * BAR)];
        let ids = editor.edit(Edit::CopyClips { clips: to }).unwrap().ids;
        // The one copied gave way where its copy landed on it.
        let both = [(BAR, BAR, 0), (2 * BAR, 2 * BAR, 0)];
        assert_eq!(clips(&editor, TRACK), both);
        let Content::Notes(pattern) = &editor.clip(ids[0]).unwrap().content else {
            unreachable!()
        };
        let remove = Edit::RemoveNotes {
            clip: ids[0],
            ids: pattern.notes.iter().map(|n| n.id).collect(),
        };
        editor.edit(remove).unwrap();
        assert!(heard(&editor, other).is_empty());
        assert_eq!(heard(&editor, TRACK).len(), 12);
    }

    #[test]
    fn a_loop_grows_with_its_clip_and_shrinks_without_losing_notes() {
        let (mut editor, clip, _) = editor();
        let to = |cycle, fill| Edit::LoopClip { clip, cycle, fill };
        let pitches = |editor: &Editor, count| -> Vec<u32> {
            let heard = heard(editor, TRACK);
            heard.iter().take(count).map(|n| n.1).collect()
        };
        editor.edit(to(4 * BAR, false)).unwrap();
        assert_eq!(clips(&editor, TRACK), [(BAR, 4 * BAR, 0)]);
        assert_eq!(heard(&editor, TRACK).len(), 4);
        editor.edit(to(1920, false)).unwrap();
        assert_eq!(heard(&editor, TRACK).len(), 16);
        // Filling it takes what was heard, and not what was hidden.
        editor.edit(to(BAR + 960, true)).unwrap();
        assert_eq!(pitches(&editor, 6), [60, 61, 60, 61, 60, 60]);
        editor.undo();
        editor.edit(to(BAR, false)).unwrap();
        assert_eq!(pitches(&editor, 4), [60, 61, 62, 63]);

        // As far as the next clip and no further.
        add(&mut editor, vec![new(TRACK, 6 * BAR, BAR)]);
        editor.edit(to(9 * BAR, false)).unwrap();
        assert_eq!(clips(&editor, TRACK)[0], (BAR, 5 * BAR, 0));
    }

    #[test]
    fn a_wrong_edit_changes_nothing() {
        let (mut editor, clip, other) = editor();
        let before = editor.song().clone();
        let good = new(TRACK, 0, BAR);
        let mut wrong = Vec::new();
        for clips in [
            vec![new(9, 0, BAR)],
            vec![good.clone(), new(TRACK, BAR, 0)],
            vec![good.clone(), new(TRACK, 960, BAR)],
            vec![new(TRACK, LONGEST, BAR)],
            vec![NewClip {
                offset: BAR,
                ..good.clone()
            }],
            vec![NewClip {
                cycle: 1,
                ..good.clone()
            }],
            vec![NewClip { cycle: 960, ..good }],
        ] {
            wrong.push(Edit::AddClips { clips });
        }
        for clips in [
            vec![place(clip, 99, 0)],
            vec![place(99, TRACK, 0)],
            vec![place(clip, TRACK, u32::MAX)],
        ] {
            wrong.push(Edit::CopyClips {
                clips: clips.clone(),
            });
            wrong.push(Edit::MoveClips { clips });
        }
        let clips = vec![place(clip, TRACK, 0), place(clip, other, 0)];
        wrong.push(Edit::MoveClips { clips });
        for (at, length) in [(0, 0), (5, u32::MAX)] {
            let clips = vec![Span { clip, at, length }];
            wrong.push(Edit::TrimClips { clips });
        }
        let clips = vec![clip, 99];
        wrong.push(Edit::RemoveClips {
            clips: clips.clone(),
        });
        wrong.push(Edit::SplitClips { clips, at: 2 * BAR });
        for (cycle, fill) in [(3, false), (LONGEST + 1, true)] {
            wrong.push(Edit::LoopClip { clip, cycle, fill });
        }
        for edit in wrong {
            assert!(editor.edit(edit.clone()).is_err(), "{edit:?}");
            assert_eq!(*editor.song(), before, "{edit:?}");
        }
    }

    #[test]
    fn a_clip_from_a_newer_version_can_be_moved_and_shortened_but_not_copied() {
        let mut song = Song::start();
        let kind = serde_json::json!({"kind": "sound", "file": "a"});
        song.tracks[0].clips[0].content = Content::Unknown(kind);
        let mut editor = Editor::new(song);
        editor.edit(shift(2, TRACK, BAR)).unwrap();
        let trim = |at, length| Edit::TrimClips {
            clips: vec![Span {
                clip: 2,
                at,
                length,
            }],
        };
        editor.edit(trim(BAR, BAR)).unwrap();
        assert!(editor.edit(trim(0, BAR)).is_err());
        let clips_to = vec![place(2, TRACK, 0)];
        let copy = Edit::CopyClips { clips: clips_to };
        assert!(editor.edit(copy).is_err());
        let split = Edit::SplitClips {
            clips: vec![2],
            at: BAR + 9,
        };
        assert!(editor.edit(split).is_err());
        assert_eq!(clips(&editor, TRACK), [(BAR, BAR, 0)]);
    }

    #[test]
    fn any_edits_can_be_undone_and_done_again() {
        let mut state = 7u32;
        let mut dice = |n: u32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) % n
        };
        // IDs are never used again, so those move on.
        let same = |editor: &Editor| Song {
            next_id: 0,
            ..editor.song().clone()
        };
        for _ in 0..200 {
            let (mut editor, _, other) = editor();
            let start = editor.done.len();
            let mut songs = vec![same(&editor)];
            for _ in 0..40 {
                let tracks = editor.song().tracks.iter();
                let mut some: Vec<Clip> = tracks.flat_map(|t| t.clips.clone()).collect();
                some.retain(|_| dice(3) == 0);
                let ids: Vec<Id> = some.iter().map(|c| c.id).collect();
                let track = [TRACK, other][dice(2) as usize];
                let at = dice(40) * 960;
                let places = some.iter().map(|c| place(c.id, track, at + c.at / 2));
                let places = places.collect();
                let edit = match (dice(8), ids.first()) {
                    (0, Some(&clip)) => Edit::LoopClip {
                        clip,
                        cycle: 960 * (1 + dice(12)),
                        fill: dice(2) == 0,
                    },
                    (1, _) => Edit::RemoveClips { clips: ids },
                    (2, _) => Edit::SplitClips { clips: ids, at },
                    (3, _) => Edit::MoveClips { clips: places },
                    (4, _) => Edit::CopyClips { clips: places },
                    (5, _) => {
                        let spans = some.iter().map(|c| Span {
                            clip: c.id,
                            at: c.at + dice(3) * 480,
                            length: 1 + dice(4 * BAR),
                        });
                        let clips = spans.collect();
                        Edit::TrimClips { clips }
                    }
                    (6, Some(&clip)) => Edit::AddNotes {
                        clip,
                        notes: new(0, 0, 1).notes[..1].to_vec(),
                    },
                    _ => Edit::AddClips {
                        clips: vec![new(track, at, 1 + dice(3 * BAR))],
                    },
                };
                let before = same(&editor);
                // Clips put on top of each other are refused.
                if editor.edit(edit).is_err() {
                    assert_eq!(same(&editor), before);
                }
                // Still a song by its own rules.
                let mut settled = editor.song().clone();
                assert!(settled.settle().unwrap().is_empty());
                assert_eq!(settled, *editor.song());
                if before != same(&editor) {
                    songs.push(same(&editor));
                }
            }
            // The loop follows the end of the song as part of the same step.
            let steps = editor.done.iter().skip(start).filter(|s| !s.joined);
            assert_eq!(steps.count(), songs.len() - 1);
            for song in songs.iter().rev().skip(1) {
                editor.undo();
                assert_eq!(same(&editor), *song);
            }
            for song in songs.iter().skip(1) {
                editor.redo();
                assert_eq!(same(&editor), *song);
            }
        }
    }
}
