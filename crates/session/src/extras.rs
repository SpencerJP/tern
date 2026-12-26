//! The parts of one synth's sound that are not parameters: imported wavetables, the modulation
//! matrix, drawn LFO shapes and the order of the effects. They are built before they are sent, and the ones they replace
//! come back to be freed, so the audio thread neither allocates nor frees.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use rtrb::{Consumer, Producer, RingBuffer};
use tern_engine::{
    Engine, FxOrder, LfoShape, ModTable, Point, Route, Sample, Table, UserSample, UserTable,
    modulation::MAX_ROUTES,
    modules::osc,
    patch::{lfo_source, table_slot},
};

/// Enough for the changes made while a table is built elsewhere, which wait for it.
const QUEUE: usize = 256;

/// Drawn shapes by LFO name, such as `lfo1`.
pub type Lfos = BTreeMap<String, Vec<Point>>;

enum Change {
    Table(usize, Option<Box<Table>>),
    Mods(Box<ModTable>),
    Shape(usize, Option<Box<LfoShape>>),
    Order(FxOrder),
    Sample(Option<Box<Sample>>),
}

/// What the audio thread no longer needs. Only ever dropped, away from that thread.
#[allow(dead_code)]
enum Used {
    Table(Box<Table>),
    Mods(Box<ModTable>),
    Shape(Box<LfoShape>),
    Sample(Box<Sample>),
}

/// What an oscillator's imported table looks like, thinned out enough to draw.
pub type Picture = Vec<Vec<f32>>;

/// A table that is being built away from here.
struct Waiting {
    id: u64,
    /// Whether anyone has been asked to build it.
    asked: bool,
}

struct State {
    /// Whether the host builds tables, so that nothing here takes long.
    elsewhere: bool,
    /// By oscillator. The audio thread takes in nothing new until there are none.
    waiting: BTreeMap<usize, Waiting>,
    last_id: u64,
    held: Arc<AtomicBool>,
    pictures: BTreeMap<usize, Picture>,
    /// By oscillator, from 0.
    tables: BTreeMap<usize, UserTable>,
    sample: Option<UserSample>,
    routes: Vec<Route>,
    lfos: Lfos,
    /// Empty means the usual order.
    fx_order: Vec<String>,
    changes: Producer<Change>,
    used: Consumer<Used>,
}

/// Everything outside the audio thread talks to this.
pub struct Extras {
    state: Mutex<State>,
    /// Counts changes to the routes and shapes, so clients know when to look again.
    version: AtomicU64,
    live: Arc<Live>,
}

/// Where modulation has each parameter just now: the parameter's place plus one above, its value
/// below, and zero for an unused slot. The audio thread writes, so there is no lock.
type Live = [AtomicU64; MAX_ROUTES];

/// The audio thread's end.
pub struct ExtrasReceiver {
    held: Arc<AtomicBool>,
    changes: Consumer<Change>,
    used: Producer<Used>,
    live: Arc<Live>,
}

pub fn extras() -> (Extras, ExtrasReceiver) {
    let (changes, incoming) = RingBuffer::new(QUEUE);
    let (outgoing, used) = RingBuffer::new(QUEUE);
    let held = Arc::new(AtomicBool::new(false));
    let state = State {
        elsewhere: false,
        waiting: BTreeMap::new(),
        last_id: 0,
        held: held.clone(),
        pictures: BTreeMap::new(),
        tables: BTreeMap::new(),
        sample: None,
        routes: Vec::new(),
        lfos: Lfos::new(),
        fx_order: Vec::new(),
        changes,
        used,
    };
    let live: Arc<Live> = Arc::new(std::array::from_fn(|_| AtomicU64::new(0)));
    let extras = Extras {
        live: live.clone(),
        state: Mutex::new(state),
        version: AtomicU64::new(0),
    };
    let receiver = ExtrasReceiver {
        held,
        live,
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
        if self.elsewhere && table.is_some() {
            self.last_id += 1;
            let (id, asked) = (self.last_id, false);
            self.waiting.insert(osc, Waiting { id, asked });
            self.pictures.remove(&osc);
        } else {
            let built = table.as_ref().map(UserTable::build).transpose()?;
            self.send_built(osc, built)?;
        }
        match table {
            Some(table) => self.tables.insert(osc, table),
            None => self.tables.remove(&osc),
        };
        self.hold();
        Ok(())
    }

    fn send_built(&mut self, osc: usize, table: Option<Box<Table>>) -> Result<(), String> {
        let picture = table.as_deref().map(osc::picture);
        self.send(Change::Table(osc, table))?;
        self.waiting.remove(&osc);
        match picture {
            Some(picture) => self.pictures.insert(osc, picture),
            None => self.pictures.remove(&osc),
        };
        Ok(())
    }

    fn hold(&self) {
        self.held.store(!self.waiting.is_empty(), Ordering::Release);
    }

    fn send_sample(&mut self, sample: Option<UserSample>) -> Result<(), String> {
        let built = sample.as_ref().map(UserSample::build).transpose()?;
        self.send(Change::Sample(built))?;
        self.sample = sample;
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

    fn send_order(&mut self, names: Vec<String>) -> Result<Vec<String>, String> {
        let (order, warnings) = FxOrder::from_names(&names);
        self.send(Change::Order(order))?;
        // The usual order is not worth saving.
        self.fx_order = if order == FxOrder::default() {
            Vec::new()
        } else {
            order.names().into_iter().map(str::to_owned).collect()
        };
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
    /// The parameters modulation is moving, and where it has them.
    pub fn live(&self) -> Vec<(usize, f32)> {
        let slots = self.live.iter().map(|slot| slot.load(Ordering::Relaxed));
        let used = slots.take_while(|packed| *packed != 0);
        used.map(|packed| ((packed >> 32) as usize - 1, f32::from_bits(packed as u32)))
            .collect()
    }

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
        self.state().send_table(osc, table)?;
        self.changed();
        Ok(())
    }

    /// Leaves the building of tables to the host, for one that has only the audio thread to run this
    /// on. The host takes each job from `next_job` and hands the result to `finish`. Until then the
    /// audio thread keeps to the sound it has, so that the new one arrives all at once.
    pub fn build_elsewhere(&self) {
        self.state().elsewhere = true;
    }

    /// The reverse, for when the host cannot do it after all. Builds what it still owes. Returns a
    /// warning for each failure.
    pub fn build_here(&self) -> Vec<String> {
        let mut state = self.state();
        state.elsewhere = false;
        let owed: Vec<usize> = state.waiting.keys().copied().collect();
        let mut warnings = Vec::new();
        for osc in owed {
            let table = state.tables.get(&osc).cloned();
            if let Err(e) = state.send_table(osc, table) {
                warnings.push(e);
                state.tables.remove(&osc);
                state.waiting.remove(&osc);
                let _ = state.send_built(osc, None);
            }
        }
        state.hold();
        drop(state);
        self.changed();
        warnings
    }

    /// A table for the host to build, and the number to give with it. Each is given once.
    pub fn next_job(&self) -> Option<(u64, UserTable)> {
        let mut state = self.state();
        let State {
            waiting, tables, ..
        } = &mut *state;
        let (osc, job) = waiting.iter_mut().find(|(_, job)| !job.asked)?;
        job.asked = true;
        Some((job.id, tables.get(osc)?.clone()))
    }

    /// Whether the host has yet to finish any table.
    pub fn waiting(&self) -> bool {
        !self.state().waiting.is_empty()
    }

    /// Takes a table the host has built, or `None` if it could not. One that has been replaced
    /// since is dropped.
    pub fn finish(&self, id: u64, table: Option<Box<Table>>) -> Result<(), String> {
        let mut state = self.state();
        let mut jobs = state.waiting.iter();
        let Some(osc) = jobs.find(|(_, job)| job.id == id).map(|(osc, _)| *osc) else {
            return Ok(());
        };
        let bad = table.is_none().then(|| state.tables.remove(&osc)).flatten();
        let sent = state.send_built(osc, table);
        state.waiting.remove(&osc);
        state.hold();
        drop(state);
        self.changed();
        sent?;
        match bad {
            Some(table) => Err(format!("wavetable \"{}\" is damaged", table.name)),
            None => Ok(()),
        }
    }

    /// What to draw for an oscillator's imported table, if it has one that is ready.
    pub fn picture(&self, osc: usize) -> Option<Picture> {
        self.state().pictures.get(&osc).cloned()
    }

    pub fn tables(&self) -> BTreeMap<usize, UserTable> {
        self.state().tables.clone()
    }

    /// Gives the noise a recording, or takes it away.
    pub fn load_sample(&self, sample: Option<UserSample>) -> Result<(), String> {
        self.state().send_sample(sample)?;
        self.changed();
        Ok(())
    }

    pub fn sample(&self) -> Option<UserSample> {
        self.state().sample.clone()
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

    /// The effects that have been moved, first to last, or nothing for the usual order.
    pub fn fx_order(&self) -> Vec<String> {
        self.state().fx_order.clone()
    }

    /// Effects left out go at the end. Nothing changes if a name is unknown or repeated.
    pub fn set_fx_order(&self, names: Vec<String>) -> Result<(), String> {
        let (_, warnings) = FxOrder::from_names(&names);
        if !warnings.is_empty() {
            return Err(warnings.join("; "));
        }
        self.state().send_order(names)?;
        self.changed();
        Ok(())
    }

    /// Takes exactly these, as when a patch is opened. Returns a warning for each failure.
    pub fn replace(
        &self,
        mut tables: BTreeMap<usize, UserTable>,
        sample: Option<UserSample>,
        routes: Vec<Route>,
        lfos: Lfos,
        fx_order: Vec<String>,
    ) -> Vec<String> {
        let mut warnings = self.replace_tables(&mut tables);
        warnings.extend(self.replace_sample(sample));
        warnings.extend(self.replace_routes(routes));
        warnings.extend(self.replace_lfos(lfos));
        warnings.extend(self.replace_order(fx_order));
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
                self.changed();
            }
        }
        warnings
    }

    fn replace_sample(&self, sample: Option<UserSample>) -> Vec<String> {
        let mut state = self.state();
        if state.sample == sample {
            return Vec::new();
        }
        let warnings = state.send_sample(sample).err().into_iter().collect();
        self.changed();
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

    fn replace_order(&self, names: Vec<String>) -> Vec<String> {
        let mut state = self.state();
        let before = state.fx_order.clone();
        let warnings = state.send_order(names).unwrap_or_else(|e| vec![e]);
        if state.fx_order != before {
            self.changed();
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
        let sample = state.sample.clone();
        let _ = state.send_sample(sample);
        let routes = state.routes.clone();
        let _ = state.send_routes(routes);
        for (name, points) in state.lfos.clone() {
            let _ = state.send_lfo(&name, Some(points));
        }
        let order = state.fx_order.clone();
        let _ = state.send_order(order);
    }

    /// The tables, routes, shapes, effect order and sample, each as text for storing in a Live set.
    pub fn to_json(&self) -> [String; 5] {
        let state = self.state();
        [
            serde_json::to_string(&state.tables),
            serde_json::to_string(&state.routes),
            serde_json::to_string(&state.lfos),
            serde_json::to_string(&state.fx_order),
            serde_json::to_string(&state.sample),
        ]
        .map(Result::unwrap_or_default)
    }

    /// The reverse of `to_json`. Anything missing or unreadable means none.
    pub fn restore(&self, [tables, routes, lfos, fx_order, sample]: [&str; 5]) -> Vec<String> {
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
            serde_json::from_str(sample).unwrap_or_default(),
            serde_json::from_str(routes).unwrap_or_default(),
            serde_json::from_str(lfos).unwrap_or_default(),
            serde_json::from_str(fx_order).unwrap_or_default(),
        )
    }
}

impl ExtrasReceiver {
    /// Notes where modulation has things, for anyone watching. Call after processing. Real-time
    /// safe.
    pub fn publish(&self, engine: &Engine) {
        let mut slots = self.live.iter();
        engine.modulated(|param, value| {
            if let Some(slot) = slots.next() {
                let packed = (param as u64 + 1) << 32 | u64::from(value.to_bits());
                slot.store(packed, Ordering::Relaxed);
            }
        });
        for slot in slots {
            slot.store(0, Ordering::Relaxed);
        }
    }

    /// Whether to leave everything as it is for now, parameters too, because a table that goes with
    /// them is still being built elsewhere. Real-time safe.
    pub fn held(&self) -> bool {
        self.held.load(Ordering::Acquire)
    }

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
                Change::Sample(sample) => engine.swap_sample(sample).map(Used::Sample),
                Change::Order(order) => {
                    engine.set_fx_order(order);
                    None
                }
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
        let hit = UserSample::from_channels("hit", 44_100, &[0.5, -0.5], &[0.5, -0.5]).unwrap();
        saved.load_sample(Some(hit)).unwrap();
        saved.set_routes(vec![route("lfo1")]).unwrap();
        let shape = vec![[0.0, 0.0, 0.0], [1.0, 1.0, 0.5]];
        saved.set_lfo("lfo1", Some(shape)).unwrap();
        saved.set_fx_order(vec!["reverb".into()]).unwrap();
        assert_eq!(saved.fx_order()[0], "reverb");
        let text = saved.to_json();

        let (again, _audio) = extras();
        let [a, b, c, d, f] = &text;
        assert!(again.restore([a, b, c, d, f]).is_empty());
        assert_eq!(again.to_json(), text);
        assert!(again.restore(["", "", "", "", ""]).is_empty());
        assert!(again.sample().is_none());
        assert!(again.fx_order().is_empty());
        assert!(again.tables().is_empty() && again.routes().is_empty() && again.lfos().is_empty());
    }

    #[test]
    fn what_the_audio_thread_publishes_can_be_read() {
        let (extras, mut audio) = extras();
        let mut engine = Engine::default();
        engine.prepare(48_000.0);
        extras.set_routes(vec![route("velocity")]).unwrap();
        audio.apply(&mut engine);
        engine.handle(tern_engine::Event::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        let (mut left, mut right) = ([0.0; 64], [0.0; 64]);
        engine.process([&mut left, &mut right], &[], &Default::default());
        audio.publish(&engine);
        let level = tern_engine::layout().index_of("osc1.level").unwrap();
        let live = extras.live();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].0, level);
        engine.reset();
        audio.publish(&engine);
        assert!(extras.live().is_empty());
    }

    #[test]
    fn a_bad_change_is_refused_and_nothing_changes() {
        let (extras, _audio) = extras();
        extras.set_routes(vec![route("env2")]).unwrap();
        let before = extras.version();
        assert!(extras.set_routes(vec![route("env9")]).is_err());
        assert!(extras.set_lfo("lfo9", None).is_err());
        assert!(extras.set_lfo("lfo1", Some(vec![[0.0, 0.0, 0.0]])).is_err());
        assert!(extras.set_fx_order(vec!["bitcrush".into()]).is_err());
        assert_eq!(extras.routes(), vec![route("env2")]);
        assert_eq!(extras.version(), before);
    }
}
