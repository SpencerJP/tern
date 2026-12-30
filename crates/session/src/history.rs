//! Undo and redo of edits made through the control server. It records only what changed, so
//! undoing never touches anything a host's automation has moved.

use std::{collections::BTreeMap, time::Duration};

use crate::extras::Contents;

/// Edits of the same kind closer together than this are one step, such as turns of a wheel.
const JOIN: Duration = Duration::from_millis(600);
/// The most steps kept.
const DEPTH: usize = 200;

/// What one edit changed, each as (before, after).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Edit {
    pub params: BTreeMap<String, (f32, f32)>,
    pub extras: Option<Box<(Contents, Contents)>>,
    pub name: Option<(String, String)>,
}

impl Edit {
    pub fn is_empty(&self) -> bool {
        self.params.values().all(|(a, b)| a == b)
            && self.extras.as_ref().is_none_or(|e| e.0 == e.1)
            && self.name.as_ref().is_none_or(|(a, b)| a == b)
    }

    /// Adds a later edit: the earliest `before` and the latest `after` of everything.
    fn join(&mut self, later: Edit) {
        for (id, (before, after)) in later.params {
            self.params.entry(id).or_insert((before, after)).1 = after;
        }
        match (&mut self.extras, later.extras) {
            (Some(mine), Some(theirs)) => mine.1 = theirs.1,
            (mine @ None, theirs) => *mine = theirs,
            _ => {}
        }
        match (&mut self.name, later.name) {
            (Some(mine), Some(theirs)) => mine.1 = theirs.1,
            (mine @ None, theirs) => *mine = theirs,
            _ => {}
        }
    }
}

/// Which edits belong together.
#[derive(Debug, Clone, PartialEq)]
pub enum Group {
    /// Everything done while one client's gesture lasted, however long.
    Gesture(u64),
    /// The same kind of edit again, if soon after.
    Kind(String),
}

#[derive(Default)]
pub struct History {
    /// Each with its number. Later ones have a higher one.
    done: Vec<(u32, Edit)>,
    undone: Vec<(u32, Edit)>,
    made: u32,
    last: Option<(Group, Duration)>,
}

impl History {
    /// `now` counts from any fixed moment, as the host likes.
    pub fn record(&mut self, edit: Edit, group: Group, now: Duration) {
        if edit.is_empty() {
            return;
        }
        let joins = self.last.as_ref().is_some_and(|(last, at)| {
            *last == group && (matches!(group, Group::Gesture(_)) || now.saturating_sub(*at) < JOIN)
        });
        match self.done.last_mut() {
            Some((_, top)) if joins => {
                top.join(edit);
                // Dragged back to where it started, so there is nothing to undo.
                if top.is_empty() {
                    self.done.pop();
                    self.last = None;
                    return;
                }
            }
            _ => {
                self.made += 1;
                self.done.push((self.made, edit));
            }
        }
        if self.done.len() > DEPTH {
            self.done.remove(0);
        }
        self.undone.clear();
        self.last = Some((group, now));
    }

    /// The step to reverse, which then becomes the one to redo.
    pub fn undo(&mut self) -> Option<Edit> {
        let step = self.done.pop()?;
        self.last = None;
        self.undone.push(step.clone());
        Some(step.1)
    }

    pub fn redo(&mut self) -> Option<Edit> {
        let step = self.undone.pop()?;
        self.last = None;
        self.done.push(step.clone());
        Some(step.1)
    }

    /// The numbers of the steps to undo and to redo next, or 0 for none.
    pub fn next(&self) -> (u32, u32) {
        let top = |steps: &[(u32, Edit)]| steps.last().map_or(0, |(number, _)| *number);
        (top(&self.done), top(&self.undone))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(id: &str, before: f32, after: f32) -> Edit {
        let params = [(id.to_owned(), (before, after))].into();
        Edit {
            params,
            ..Edit::default()
        }
    }

    fn kind(name: &str) -> Group {
        Group::Kind(name.into())
    }

    #[test]
    fn a_gesture_is_one_step_however_long_it_takes() {
        let mut history = History::default();
        let start = Duration::from_secs(1);
        history.record(set("a", 0.0, 1.0), Group::Gesture(1), start);
        history.record(set("a", 1.0, 2.0), Group::Gesture(1), start + 10 * JOIN);
        history.record(set("b", 5.0, 6.0), Group::Gesture(1), start + 11 * JOIN);
        let step = history.undo().unwrap();
        assert_eq!(step.params["a"], (0.0, 2.0));
        assert_eq!(step.params["b"], (5.0, 6.0));
        assert_eq!(history.next(), (0, 1));
    }

    #[test]
    fn quick_edits_of_a_kind_join_and_slow_ones_do_not() {
        let mut history = History::default();
        let start = Duration::from_secs(1);
        history.record(set("a", 0.0, 1.0), kind("a"), start);
        history.record(set("a", 1.0, 2.0), kind("a"), start + JOIN / 2);
        history.record(set("a", 2.0, 3.0), kind("a"), start + JOIN * 3);
        assert_eq!(history.undo().unwrap().params["a"], (2.0, 3.0));
        assert_eq!(history.undo().unwrap().params["a"], (0.0, 2.0));
        assert!(history.undo().is_none());
        assert_eq!(history.next(), (0, 1));
        assert_eq!(history.redo().unwrap().params["a"], (0.0, 2.0));
        assert_eq!(history.next(), (1, 2));
        // A number is never used again, though its step is gone.
        history.record(set("a", 2.0, 4.0), kind("a"), start + JOIN * 9);
        assert_eq!(history.next(), (3, 0));
    }

    #[test]
    fn a_new_edit_forgets_what_was_undone_and_a_non_change_is_no_step() {
        let mut history = History::default();
        let now = Duration::from_secs(1);
        history.record(set("a", 0.0, 1.0), kind("a"), now);
        history.undo();
        history.record(set("b", 0.0, 0.0), kind("b"), now);
        assert_eq!(history.next(), (0, 1));
        history.record(set("b", 0.0, 1.0), kind("b"), now);
        assert_eq!(history.next(), (2, 0));
        // Back to the start within the same drag.
        history.record(set("b", 1.0, 0.0), kind("b"), now);
        assert_eq!(history.next(), (0, 0));
    }
}
