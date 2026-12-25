//! Saved presets as a web page's audio thread holds them. Only the page can reach the browser's storage, so it
//! hands over what was saved before, and is told of each change to keep.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use crate::presets::Store;

/// A preset's new text by name, or `None` if it was deleted.
pub type Change = (String, Option<String>);

#[derive(Default)]
struct State {
    presets: BTreeMap<String, String>,
    changes: Vec<Change>,
}

#[derive(Clone, Default)]
pub struct Kept(Arc<Mutex<State>>);

impl Kept {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes one that the page already has, so it is not sent back.
    pub fn seed(&self, name: &str, text: &str) {
        self.state().presets.insert(name.into(), text.into());
    }

    /// What has changed since last asked.
    pub fn changes(&self) -> Vec<Change> {
        std::mem::take(&mut self.state().changes)
    }
}

impl State {
    /// Names differ by more than case, as the files on a PC must.
    fn name_of(&self, name: &str) -> Option<String> {
        let mut names = self.presets.keys();
        names.find(|n| n.eq_ignore_ascii_case(name)).cloned()
    }

    fn forget(&mut self, name: &str) -> bool {
        let Some(old) = self.name_of(name) else {
            return false;
        };
        self.presets.remove(&old);
        self.changes.push((old, None));
        true
    }
}

impl Store for Kept {
    fn names(&self) -> Vec<String> {
        self.state().presets.keys().cloned().collect()
    }

    fn read(&self, name: &str) -> Result<Option<String>, String> {
        let state = self.state();
        let found = state.name_of(name);
        Ok(found.and_then(|n| state.presets.get(&n).cloned()))
    }

    fn write(&self, name: &str, text: &str) -> Result<(), String> {
        let mut state = self.state();
        state.forget(name);
        state.presets.insert(name.into(), text.into());
        state.changes.push((name.into(), Some(text.into())));
        Ok(())
    }

    fn remove(&self, name: &str) -> Result<bool, String> {
        Ok(self.state().forget(name))
    }
}
