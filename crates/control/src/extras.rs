//! The parts of one synth's sound that are not parameters: imported wavetables, the modulation
//! matrix and drawn LFO shapes. They are built before they are sent, and the ones they replace
//! come back to be freed, so the audio thread neither allocates nor frees.

use std::{
    collections::BTreeMap,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use rtrb::{Consumer, Producer, RingBuffer};
use tern_engine::{
    Engine, LfoShape, ModTable, Point, Route, Table, UserTable,
    patch::{lfo_source, table_slot},
};

const QUEUE: usize = 64;

/// Drawn shapes by LFO name, such as `lfo1`.
pub type Lfos = BTreeMap<String, Vec<Point>>;

enum Change {
    Table(usize, Option<Box<Table>>),
    Mods(Box<ModTable>),
    Shape(usize, Option<Box<LfoShape>>),
}

/// What the audio thread no longer needs. Only ever dropped, away from that thread.
#[allow(dead_code)]
enum Used {
    Table(Box<Table>),
    Mods(Box<ModTable>),
    Shape(Box<LfoShape>),
}

struct State {
    /// By oscillator, from 0.
    tables: BTreeMap<usize, UserTable>,
    routes: Vec<Route>,
    lfos: Lfos,
    changes: Producer<Change>,
    used: Consumer<Used>,
}

/// Everything outside the audio thread talks to this.
pub struct Extras {
    state: Mutex<State>,
    /// Counts changes to the routes and shapes, so clients know when to look again.
    version: AtomicU64,
}

/// The audio thread's end.
pub struct ExtrasReceiver {
    changes: Consumer<Change>,
    used: Producer<Used>,
}

pub fn extras() -> (Extras, ExtrasReceiver) {
    let (changes, incoming) = RingBuffer::new(QUEUE);
    let (outgoing, used) = RingBuffer::new(QUEUE);
    let state = State {
        tables: BTreeMap::new(),
        routes: Vec::new(),
        lfos: Lfos::new(),
        changes,
        used,
    };
    let extras = Extras {
        state: Mutex::new(state),
        version: AtomicU64::new(0),
    };
    let receiver = ExtrasReceiver {
        changes: incoming,
        used: outgoing,
    };
    (extras, receiver)
}

impl State {
    fn send(&mut self, change: Change) -> Result<(), String> {
        while self.used.pop().is_ok() {}
        self.changes
            .push(change)
            .map_err(|_| "audio is not running, so no more changes can wait".into())
    }

    fn send_table(&mut self, osc: usize, table: Option<UserTable>) -> Result<(), String> {
        let built = table.as_ref().map(UserTable::build).transpose()?;
        self.send(Change::Table(osc, built))?;
        match table {
            Some(table) => self.tables.insert(osc, table),
            None => self.tables.remove(&osc),
        };
        Ok(())
    }

    /// Keeps every route, including any this version cannot use, and returns a warning for each
    /// of those.
    fn send_routes(&mut self, routes: Vec<Route>) -> Result<Vec<String>, String> {
        let (table, warnings) = ModTable::build(&routes);
        self.send(Change::Mods(table))?;
        self.routes = routes;
        Ok(warnings)
    }

    fn send_lfo(&mut self, name: &str, points: Option<Vec<Point>>) -> Result<(), String> {
        let source = lfo_source(name).ok_or_else(|| format!("there is no \"{name}\""))?;
        let shape = points.as_deref().map(LfoShape::from_points).transpose()?;
        self.send(Change::Shape(source, shape))?;
        match points {
            Some(points) => self.lfos.insert(name.to_owned(), points),
            None => self.lfos.remove(name),
        };
        Ok(())
    }
}

impl Extras {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self) {
        self.version.fetch_add(1, Ordering::Relaxed);
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }

    /// Gives oscillator `osc`, from 0, a table, or takes it away.
    pub fn load_table(&self, osc: usize, table: Option<UserTable>) -> Result<(), String> {
        self.state().send_table(osc, table)
    }

    pub fn tables(&self) -> BTreeMap<usize, UserTable> {
        self.state().tables.clone()
    }

    pub fn routes(&self) -> Vec<Route> {
        self.state().routes.clone()
    }

    pub fn lfos(&self) -> Lfos {
        self.state().lfos.clone()
    }

    /// Replaces the matrix. Nothing changes if any route is unusable.
    pub fn set_routes(&self, routes: Vec<Route>) -> Result<(), String> {
        let (_, warnings) = ModTable::build(&routes);
        if !warnings.is_empty() {
            return Err(warnings.join("; "));
        }
        self.state().send_routes(routes)?;
        self.changed();
        Ok(())
    }

    /// Draws an LFO's custom shape, or with `None` forgets it.
    pub fn set_lfo(&self, name: &str, points: Option<Vec<Point>>) -> Result<(), String> {
        self.state().send_lfo(name, points)?;
        self.changed();
        Ok(())
    }

    /// Takes exactly these, as when a patch is opened. Returns a warning for each failure.
    pub fn replace(
        &self,
        mut tables: BTreeMap<usize, UserTable>,
        routes: Vec<Route>,
        lfos: Lfos,
    ) -> Vec<String> {
        let mut warnings = self.replace_tables(&mut tables);
        warnings.extend(self.replace_routes(routes));
        warnings.extend(self.replace_lfos(lfos));
        warnings
    }

    fn replace_tables(&self, wanted: &mut BTreeMap<usize, UserTable>) -> Vec<String> {
        let mut state = self.state();
        let mut slots: Vec<usize> = state.tables.keys().chain(wanted.keys()).copied().collect();
        slots.sort_unstable();
        slots.dedup();
        let mut warnings = Vec::new();
        for osc in slots {
            let table = wanted.remove(&osc);
            if state.tables.get(&osc) != table.as_ref() {
                warnings.extend(state.send_table(osc, table).err());
            }
        }
        warnings
    }

    fn replace_routes(&self, routes: Vec<Route>) -> Vec<String> {
        let mut state = self.state();
        if state.routes == routes {
            return Vec::new();
        }
        let warnings = state.send_routes(routes).unwrap_or_else(|e| vec![e]);
        self.changed();
        warnings
    }

    fn replace_lfos(&self, mut wanted: Lfos) -> Vec<String> {
        let mut state = self.state();
        let mut names: Vec<String> = state.lfos.keys().chain(wanted.keys()).cloned().collect();
        names.sort_unstable();
        names.dedup();
        let mut warnings = Vec::new();
        for name in names {
            let points = wanted.remove(&name);
            if state.lfos.get(&name) != points.as_ref() {
                warnings.extend(state.send_lfo(&name, points).err());
                self.changed();
            }
        }
        warnings
    }

    /// Sends everything again, for an audio side that may have missed some.
    pub fn resend(&self) {
        let mut state = self.state();
        // It all worked before, so only a full queue could stop it.
        for (osc, table) in state.tables.clone() {
            let _ = state.send_table(osc, Some(table));
        }
        let routes = state.routes.clone();
        let _ = state.send_routes(routes);
        for (name, points) in state.lfos.clone() {
            let _ = state.send_lfo(&name, Some(points));
        }
    }

    /// The tables, routes and shapes, each as text for storing in a Live set.
    pub fn to_json(&self) -> [String; 3] {
        let state = self.state();
        [
            serde_json::to_string(&state.tables),
            serde_json::to_string(&state.routes),
            serde_json::to_string(&state.lfos),
        ]
        .map(Result::unwrap_or_default)
    }

    /// The reverse of `to_json`. Anything missing or unreadable means none.
    pub fn restore(&self, [tables, routes, lfos]: [&str; 3]) -> Vec<String> {
        let tables: BTreeMap<String, UserTable> =
            serde_json::from_str(tables).unwrap_or_else(|_| BTreeMap::new());
        // Saved by slot number; older sets used the same form.
        let tables = tables
            .into_iter()
            .filter_map(|(slot, table)| {
                let osc = slot.parse().ok().or_else(|| table_slot(&slot))?;
                Some((osc, table))
            })
            .collect();
        self.replace(
            tables,
            serde_json::from_str(routes).unwrap_or_default(),
            serde_json::from_str(lfos).unwrap_or_default(),
        )
    }
}

impl ExtrasReceiver {
    /// Real-time safe.
    pub fn apply(&mut self, engine: &mut Engine) {
        // Only take a change if there is room to send the old object back.
        while !self.used.is_full() {
            let Ok(change) = self.changes.pop() else {
                return;
            };
            let old = match change {
                Change::Table(osc, table) => engine.swap_table(osc, table).map(Used::Table),
                Change::Mods(mods) => Some(Used::Mods(engine.swap_mods(mods))),
                Change::Shape(source, shape) => engine.swap_shape(source, shape).map(Used::Shape),
            };
            if let Some(old) = old {
                // Cannot fail: there was room, and only this thread adds.
                if let Err(rtrb::PushError::Full(old)) = self.used.push(old) {
                    std::mem::forget(old);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(src: &str) -> Route {
        Route {
            src: src.into(),
            dst: "osc1.level".into(),
            amount: -0.5,
            bipolar: false,
            via: None,
        }
    }

    #[test]
    fn everything_survives_saving_and_restoring() {
        let (saved, _audio) = extras();
        let table = UserTable::from_samples("mine", &[0.0, 1.0, 0.0, -1.0]).unwrap();
        saved.load_table(2, Some(table)).unwrap();
        saved.set_routes(vec![route("lfo1")]).unwrap();
        let shape = vec![[0.0, 0.0, 0.0], [1.0, 1.0, 0.5]];
        saved.set_lfo("lfo1", Some(shape)).unwrap();
        let text = saved.to_json();

        let (again, _audio) = extras();
        let [a, b, c] = &text;
        assert!(again.restore([a, b, c]).is_empty());
        assert_eq!(again.to_json(), text);
        assert!(again.restore(["", "", ""]).is_empty());
        assert!(again.tables().is_empty() && again.routes().is_empty() && again.lfos().is_empty());
    }

    #[test]
    fn a_bad_change_is_refused_and_nothing_changes() {
        let (extras, _audio) = extras();
        extras.set_routes(vec![route("env2")]).unwrap();
        let before = extras.version();
        assert!(extras.set_routes(vec![route("env9")]).is_err());
        assert!(extras.set_lfo("lfo9", None).is_err());
        assert!(extras.set_lfo("lfo1", Some(vec![[0.0, 0.0, 0.0]])).is_err());
        assert_eq!(extras.routes(), vec![route("env2")]);
        assert_eq!(extras.version(), before);
    }
}
