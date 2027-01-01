//! Edits to a track's effects. There are few of them, so what is kept for undo is the whole list
//! before and after.

use std::collections::BTreeMap;

use super::{Change, Editor};
use crate::document::{Id, Lane, Target};
use crate::effects::{Effect, FX, MOST_EFFECTS};

const NO_EFFECT: &str = "there is no such effect";

/// A track's effects, and its automation if the edit changed that too.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Row {
    pub effects: Vec<Effect>,
    pub lanes: Option<Vec<Lane>>,
}

impl From<Vec<Effect>> for Row {
    fn from(effects: Vec<Effect>) -> Self {
        let lanes = None;
        Self { effects, lanes }
    }
}

fn check(params: &BTreeMap<String, f32>) -> Result<(), String> {
    match params.iter().find(|(_, value)| !value.is_finite()) {
        Some((name, _)) => Err(format!("{name} is not a number")),
        None => Ok(()),
    }
}

impl Editor {
    /// Where an effect is: its track's place in the song, and its own in the track.
    fn find_effect(&self, effect: Id) -> Result<(usize, usize), String> {
        let mut tracks = self.song.tracks.iter().enumerate();
        let found = tracks.find_map(|(at, track)| {
            let its = track.effects.iter().position(|e| e.id == effect)?;
            Some((at, its))
        });
        found.ok_or_else(|| NO_EFFECT.into())
    }

    /// What it is to have the effects of a track be these.
    fn change_effects(&self, track: usize, to: Vec<Effect>) -> Change {
        let track = &self.song.tracks[track];
        Change::Effects {
            track: track.id,
            from: track.effects.clone().into(),
            to: to.into(),
        }
    }

    pub(super) fn add_effect(
        &mut self,
        track: Id,
        effect: String,
        params: BTreeMap<String, f32>,
        at: Option<u32>,
    ) -> Result<(Change, Id), String> {
        let track = self.place(track)?;
        let mut to = self.song.tracks[track].effects.clone();
        check(&params)?;
        if effect.is_empty() {
            return Err("an effect needs a name".into());
        }
        if to.len() >= MOST_EFFECTS {
            return Err(format!("a track has at most {MOST_EFFECTS} effects"));
        }
        let id = self.song.next_id;
        self.song.next_id = id.checked_add(1).ok_or("the song has run out of IDs")?;
        let at = at.and_then(|at| usize::try_from(at).ok());
        let new = Effect {
            id,
            kind: FX.into(),
            effect,
            on: true,
            params,
            rest: Default::default(),
        };
        to.insert(at.unwrap_or(to.len()).min(to.len()), new);
        Ok((self.change_effects(track, to), id))
    }

    pub(super) fn set_effect(
        &self,
        effect: Id,
        on: Option<bool>,
        params: BTreeMap<String, f32>,
    ) -> Result<Change, String> {
        let (track, at) = self.find_effect(effect)?;
        check(&params)?;
        let mut to = self.song.tracks[track].effects.clone();
        let its = &mut to[at];
        its.on = on.unwrap_or(its.on);
        its.params.extend(params);
        Ok(self.change_effects(track, to))
    }

    /// `to` is its place, from 0. Past the end is the last.
    pub(super) fn move_effect(&self, effect: Id, to: u32) -> Result<Change, String> {
        let (track, at) = self.find_effect(effect)?;
        let mut all = self.song.tracks[track].effects.clone();
        let moved = all.remove(at);
        let to = usize::try_from(to).unwrap_or(all.len()).min(all.len());
        all.insert(to, moved);
        Ok(self.change_effects(track, all))
    }

    pub(super) fn remove_effect(&self, effect: Id) -> Result<Change, String> {
        let (at, its) = self.find_effect(effect)?;
        let track = &self.song.tracks[at];
        let mut to = track.effects.clone();
        to.remove(its);
        let moves =
            |l: &Lane| matches!(l.target, Target::Effect { effect: its, .. } if its == effect);
        if !track.lanes.iter().any(moves) {
            return Ok(self.change_effects(at, to));
        }
        let left = track.lanes.iter().filter(|l| !moves(l)).cloned();
        Ok(Change::Effects {
            track: track.id,
            from: Row {
                effects: track.effects.clone(),
                lanes: Some(track.lanes.clone()),
            },
            to: Row {
                effects: to,
                lanes: Some(left.collect()),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edit, File, Point, Song};

    fn add(editor: &mut Editor, effect: &str, at: Option<u32>) -> Id {
        let params = BTreeMap::from([("mix".into(), 100.0)]);
        let effect = effect.to_owned();
        let edit = Edit::AddEffect {
            track: 1,
            effect,
            params,
            at,
        };
        editor.edit(edit).unwrap().ids[0]
    }

    fn names(editor: &Editor) -> Vec<&str> {
        let effects = editor.song().tracks[0].effects.iter();
        effects.map(|e| e.effect.as_str()).collect()
    }

    fn set(effect: Id, value: f32) -> Edit {
        Edit::SetEffect {
            effect,
            on: None,
            params: BTreeMap::from([("mix".into(), value)]),
        }
    }

    #[test]
    fn effects_are_put_in_moved_and_taken_out_and_all_of_it_undoes() {
        let mut editor = Editor::new(Song::start());
        let eq = add(&mut editor, "eq", None);
        let reverb = add(&mut editor, "reverb", None);
        add(&mut editor, "filter", Some(1));
        assert_eq!(names(&editor), ["eq", "filter", "reverb"]);
        let to = Edit::MoveEffect { effect: eq, to: 9 };
        editor.edit(to).unwrap();
        assert_eq!(names(&editor), ["filter", "reverb", "eq"]);
        editor.edit(Edit::RemoveEffect { effect: reverb }).unwrap();
        assert_eq!(names(&editor), ["filter", "eq"]);
        editor.undo();
        editor.undo();
        assert_eq!(names(&editor), ["eq", "filter", "reverb"]);
        for _ in 0..3 {
            editor.undo();
        }
        assert!(names(&editor).is_empty() && !editor.can_undo());
    }

    #[test]
    fn turning_a_knob_is_one_step_and_leaves_the_others() {
        let mut editor = Editor::new(Song::start());
        let eq = add(&mut editor, "eq", None);
        editor.edit(set(eq, 50.0)).unwrap();
        for value in [40.0, 30.0] {
            editor.join(set(eq, value)).unwrap();
        }
        let off = Edit::SetEffect {
            effect: eq,
            on: Some(false),
            params: BTreeMap::from([("low.gain".into(), 3.0)]),
        };
        editor.edit(off).unwrap();
        let now = |editor: &Editor| editor.song().tracks[0].effects[0].clone();
        assert_eq!((now(&editor).on, now(&editor).params.len()), (false, 2));
        editor.undo();
        assert_eq!((now(&editor).on, now(&editor).params["mix"]), (true, 30.0));
        editor.undo();
        assert_eq!(now(&editor).params["mix"], 100.0);
    }

    #[test]
    fn automation_goes_and_comes_back_with_its_effect() {
        let mut editor = Editor::new(Song::start());
        let eq = add(&mut editor, "eq", None);
        let automate = |effect| Edit::AddLane {
            track: 1,
            target: Target::Effect {
                effect,
                param: "mix".into(),
            },
            points: vec![Point { at: 0, value: 0.5 }],
        };
        assert!(editor.edit(automate(99)).is_err());
        editor.edit(automate(eq)).unwrap();
        let done = editor.edit(Edit::RemoveEffect { effect: eq }).unwrap();
        assert_eq!(done.lanes, [1]);
        assert!(editor.song().tracks[0].lanes.is_empty());
        let done = editor.undo();
        assert_eq!((done.lanes.len(), names(&editor).len()), (1, 1));
        assert_eq!(editor.song().tracks[0].lanes.len(), 1);
    }

    #[test]
    fn what_makes_no_sense_changes_nothing() {
        let mut editor = Editor::new(Song::start());
        let eq = add(&mut editor, "eq", None);
        let before = editor.song().clone();
        let more = |track, effect: &str| Edit::AddEffect {
            track,
            effect: effect.into(),
            params: BTreeMap::new(),
            at: None,
        };
        for edit in [
            more(9, "eq"),
            more(1, ""),
            set(99, 1.0),
            set(eq, f32::NAN),
            Edit::MoveEffect { effect: 99, to: 0 },
            Edit::RemoveEffect { effect: 1 },
        ] {
            assert!(editor.edit(edit.clone()).is_err(), "{edit:?}");
            assert_eq!(*editor.song(), before, "{edit:?}");
        }
        for _ in 1..MOST_EFFECTS {
            add(&mut editor, "eq", None);
        }
        assert!(editor.edit(more(1, "eq")).is_err());
        let song = editor.song().clone();
        let patches = Default::default();
        let text = File { song, patches }.to_json();
        assert_eq!(File::parse(&text).unwrap().0.song, *editor.song());
    }
}
