//! The imported wavetables of one synth, and their way to the audio thread. They are built
//! before they are sent, and the ones they replace come back to be freed, so the audio thread
//! neither allocates nor frees.

use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use rtrb::{Consumer, Producer, RingBuffer};
use tern_engine::{Engine, Table, UserTable};

const QUEUE: usize = 32;

type Change = (usize, Option<Box<Table>>);

struct State {
    /// By oscillator, from 0.
    loaded: BTreeMap<usize, UserTable>,
    changes: Producer<Change>,
    used: Consumer<Box<Table>>,
}

/// Everything outside the audio thread talks to this.
pub struct Tables(Mutex<State>);

/// The audio thread's end.
pub struct TableReceiver {
    changes: Consumer<Change>,
    used: Producer<Box<Table>>,
}

pub fn tables() -> (Tables, TableReceiver) {
    let (changes, incoming) = RingBuffer::new(QUEUE);
    let (outgoing, used) = RingBuffer::new(QUEUE);
    let state = State {
        loaded: BTreeMap::new(),
        changes,
        used,
    };
    let receiver = TableReceiver {
        changes: incoming,
        used: outgoing,
    };
    (Tables(Mutex::new(state)), receiver)
}

impl State {
    fn send(&mut self, osc: usize, table: Option<Box<Table>>) -> Result<(), String> {
        while self.used.pop().is_ok() {}
        self.changes
            .push((osc, table))
            .map_err(|_| "audio is not running, so no more changes can wait".into())
    }
}

impl Tables {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Gives oscillator `osc`, from 0, a table, or takes it away.
    pub fn load(&self, osc: usize, table: Option<UserTable>) -> Result<(), String> {
        let built = table.as_ref().map(UserTable::build).transpose()?;
        let mut state = self.state();
        state.send(osc, built)?;
        match table {
            Some(table) => state.loaded.insert(osc, table),
            None => state.loaded.remove(&osc),
        };
        Ok(())
    }

    pub fn loaded(&self) -> BTreeMap<usize, UserTable> {
        self.state().loaded.clone()
    }

    /// Loads exactly these, as when a patch is opened. Returns a warning for each failure.
    pub fn replace(&self, mut wanted: BTreeMap<usize, UserTable>) -> Vec<String> {
        let old = self.loaded();
        let slots: Vec<usize> = old.keys().chain(wanted.keys()).copied().collect();
        let mut warnings = Vec::new();
        for osc in slots {
            let table = wanted.remove(&osc);
            if old.get(&osc) == table.as_ref() {
                continue;
            }
            // A slot seen twice was handled the first time.
            if table.is_none() && !self.loaded().contains_key(&osc) {
                continue;
            }
            if let Err(e) = self.load(osc, table) {
                warnings.push(e);
            }
        }
        warnings
    }

    /// Sends every table again, for an audio side that may have missed some.
    pub fn resend(&self) {
        for (osc, table) in self.loaded() {
            // It loaded before, so only a full queue can stop it.
            let _ = self.load(osc, Some(table));
        }
    }

    /// For storing in a Live set.
    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.state().loaded).unwrap_or_default()
    }

    /// The reverse of `to_json`. Anything unreadable means no tables.
    pub fn restore(&self, text: &str) -> Vec<String> {
        self.replace(serde_json::from_str(text).unwrap_or_default())
    }
}

impl TableReceiver {
    /// Real-time safe.
    pub fn apply(&mut self, engine: &mut Engine) {
        // Only take a change if there is room to send the old table back.
        while !self.used.is_full() {
            let Ok((osc, table)) = self.changes.pop() else {
                return;
            };
            if let Some(old) = engine.swap_table(osc, table) {
                // Cannot fail: there was room, and only this thread adds.
                if let Err(rtrb::PushError::Full(old)) = self.used.push(old) {
                    std::mem::forget(old);
                }
            }
        }
    }
}
