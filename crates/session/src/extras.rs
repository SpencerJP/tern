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
    Engine, FxOrder, LfoShape, ModTable, Playhead, Point, Route, SHOWN_VOICES, Sample, Table,
    TableData, UserSample, UserTable,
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

/// Something imported to be unpacked into what the engine reads, which takes a while.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    Table(Arc<UserTable>),
    Sample(Arc<UserSample>),
}

impl Job {
    /// Does it, on any thread but the audio thread. The result is for `Extras::finish`, which also
    /// takes a table's `halved`.
    pub fn run(&self) -> Result<TableData, String> {
        match self {
            Self::Table(table) => Ok(table.build()?.into_data()),
            Self::Sample(sample) => {
                let Sample {
                    mut left, right, ..
                } = *sample.build()?;
                left.extend(right);
                Ok(TableData::Whole(left))
            }
        }
    }
}

/// Where the result of a job goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    /// By oscillator, from 0.
    Table(usize),
    Sample,
}

/// A job that is being done away from here.
struct Waiting {
    id: u64,
    /// Whether anyone has been asked to do it.
    asked: bool,
}

/// Everything here that belongs to the sound, as it was at some moment. Imported things can be
/// megabytes, so they are shared, not copied.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Contents {
    /// By oscillator, from 0.
    tables: BTreeMap<usize, Arc<UserTable>>,
    sample: Option<Arc<UserSample>>,
    routes: Vec<Route>,
    lfos: Lfos,
    /// Empty means the usual order.
    fx_order: Vec<String>,
}

struct State {
    /// Whether the host does the jobs, so that nothing here takes long.
    elsewhere: bool,
    /// The audio thread takes in nothing new until there are none.
    waiting: BTreeMap<Place, Waiting>,
    last_id: u64,
    held: Arc<AtomicBool>,
    pictures: BTreeMap<usize, Picture>,
    now: Contents,
    changes: Producer<Change>,
    used: Consumer<Used>,
}

/// Everything outside the audio thread talks to this.
pub struct Extras {
    state: Mutex<State>,
    /// Counts changes to the routes and shapes, so clients know when to look again.
    version: AtomicU64,
    live: Arc<Live>,
    heads: Arc<Heads>,
}

/// Room for every envelope and LFO of every voice that is shown.
const HEADS: usize = SHOWN_VOICES * 12;

/// Where the envelopes and LFOs have got to, each one `Head` packed into a number, and zero for an
/// unused slot. As `Live`: written by the audio thread with no lock.
type Heads = [AtomicU64; HEADS];

/// One voice's place in one envelope or LFO.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Head {
    /// Its place in `modulation::sources()`.
    pub source: usize,
    pub voice: u8,
    pub at: Playhead,
}

impl Head {
    /// From the bottom: level and progress, 16 bits each, then the stage, the voice and the
    /// source plus one, 8 bits each.
    fn pack(self) -> u64 {
        let part = |v: f32| u64::from((v.clamp(0.0, 1.0) * 65535.0).round() as u16);
        part(self.at.level)
            | part(self.at.progress) << 16
            | u64::from(self.at.stage) << 32
            | u64::from(self.voice) << 40
            | (self.source as u64 + 1) << 48
    }

    fn unpack(packed: u64) -> Self {
        let part = |shift: u32| f32::from((packed >> shift) as u16) / 65535.0;
        Self {
            source: (packed >> 48) as usize - 1,
            voice: (packed >> 40) as u8,
            at: Playhead {
                stage: (packed >> 32) as u8,
                progress: part(16),
                level: part(0),
            },
        }
    }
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
    heads: Arc<Heads>,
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
        now: Contents::default(),
        changes,
        used,
    };
    let live: Arc<Live> = Arc::new(std::array::from_fn(|_| AtomicU64::new(0)));
    let heads: Arc<Heads> = Arc::new(std::array::from_fn(|_| AtomicU64::new(0)));
    let extras = Extras {
        live: live.clone(),
        heads: heads.clone(),
        state: Mutex::new(state),
        version: AtomicU64::new(0),
    };
    let receiver = ExtrasReceiver {
        held,
        live,
        heads,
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

    fn send_table(&mut self, osc: usize, table: Option<Arc<UserTable>>) -> Result<(), String> {
        if self.elsewhere && table.is_some() {
            self.wait_for(Place::Table(osc));
            self.pictures.remove(&osc);
        } else {
            let built = table.as_ref().map(|t| t.build()).transpose()?;
            self.send_built(osc, built)?;
        }
        match table {
            Some(table) => self.now.tables.insert(osc, table),
            None => self.now.tables.remove(&osc),
        };
        self.hold();
        Ok(())
    }

    fn send_built(&mut self, osc: usize, table: Option<Box<Table>>) -> Result<(), String> {
        let picture = table.as_deref().map(osc::picture);
        self.send(Change::Table(osc, table))?;
        self.waiting.remove(&Place::Table(osc));
        match picture {
            Some(picture) => self.pictures.insert(osc, picture),
            None => self.pictures.remove(&osc),
        };
        Ok(())
    }

    fn wait_for(&mut self, place: Place) {
        self.last_id += 1;
        let (id, asked) = (self.last_id, false);
        self.waiting.insert(place, Waiting { id, asked });
    }

    /// What a place should have, if it should have anything.
    fn job(&self, place: Place) -> Option<Job> {
        match place {
            Place::Table(osc) => self.now.tables.get(&osc).cloned().map(Job::Table),
            Place::Sample => self.now.sample.clone().map(Job::Sample),
        }
    }

    /// Leaves a place with nothing.
    fn empty(&mut self, place: Place) {
        self.waiting.remove(&place);
        // Only a full queue could stop either, and then there is no audio to change.
        let _ = match place {
            Place::Table(osc) => self.send_table(osc, None),
            Place::Sample => self.send_sample(None),
        };
    }

    fn hold(&self) {
        self.held.store(!self.waiting.is_empty(), Ordering::Release);
    }

    fn send_sample(&mut self, sample: Option<Arc<UserSample>>) -> Result<(), String> {
        if self.elsewhere && sample.is_some() {
            self.wait_for(Place::Sample);
        } else {
            let built = sample.as_ref().map(|s| s.build()).transpose()?;
            self.send(Change::Sample(built))?;
            self.waiting.remove(&Place::Sample);
        }
        self.now.sample = sample;
        self.hold();
        Ok(())
    }

    /// Keeps every route, including any this version cannot use, and returns a warning for each
    /// of those.
    fn send_routes(&mut self, routes: Vec<Route>) -> Result<Vec<String>, String> {
        let (table, warnings) = ModTable::build(&routes);
        self.send(Change::Mods(table))?;
        self.now.routes = routes;
        Ok(warnings)
    }

    fn send_order(&mut self, names: Vec<String>) -> Result<Vec<String>, String> {
        let (order, warnings) = FxOrder::from_names(&names);
        self.send(Change::Order(order))?;
        // The usual order is not worth saving.
        self.now.fx_order = if order == FxOrder::default() {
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
            Some(points) => self.now.lfos.insert(name.to_owned(), points),
            None => self.now.lfos.remove(name),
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

    /// Where the envelopes and LFOs have got to, the newest voice's first.
    pub fn playheads(&self) -> Vec<Head> {
        let slots = self.heads.iter().map(|slot| slot.load(Ordering::Relaxed));
        let used = slots.take_while(|packed| *packed != 0);
        used.map(Head::unpack).collect()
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
        self.state().send_table(osc, table.map(Arc::new))?;
        self.changed();
        Ok(())
    }

    /// Leaves the slow work to the host, for one that has only the audio thread to run this on. The
    /// host takes each job from `next_job` and hands the result to `finish`. Until then the audio
    /// thread keeps to the sound it has, so that the new one arrives all at once.
    pub fn build_elsewhere(&self) {
        self.state().elsewhere = true;
    }

    /// The reverse, for when the host cannot do it after all. Does what it still owes. Returns a
    /// warning for each failure.
    pub fn build_here(&self) -> Vec<String> {
        let mut state = self.state();
        state.elsewhere = false;
        let owed: Vec<Place> = state.waiting.keys().copied().collect();
        let mut warnings = Vec::new();
        for place in owed {
            let done = match state.job(place) {
                Some(Job::Table(table)) if let Place::Table(osc) = place => {
                    state.send_table(osc, Some(table))
                }
                Some(Job::Sample(sample)) => state.send_sample(Some(sample)),
                _ => Ok(()),
            };
            if let Err(e) = done {
                warnings.push(e);
                state.empty(place);
            }
        }
        state.hold();
        drop(state);
        self.changed();
        warnings
    }

    /// A job for the host, and the number to give with its result. Each is given once.
    pub fn next_job(&self) -> Option<(u64, Job)> {
        let mut state = self.state();
        let (place, waiting) = state.waiting.iter_mut().find(|(_, w)| !w.asked)?;
        waiting.asked = true;
        let (place, id) = (*place, waiting.id);
        Some((id, state.job(place)?))
    }

    /// Whether the host has yet to finish any job.
    pub fn waiting(&self) -> bool {
        !self.state().waiting.is_empty()
    }

    /// Takes what `Job::run` made, or nothing at all if it failed. The result of a job that has been
    /// replaced since is dropped.
    pub fn finish(&self, id: u64, data: TableData) -> Result<(), String> {
        let mut state = self.state();
        let mut jobs = state.waiting.iter();
        let Some(place) = jobs.find(|(_, w)| w.id == id).map(|(place, _)| *place) else {
            return Ok(());
        };
        let sent = match (place, state.job(place), data) {
            (Place::Table(osc), Some(Job::Table(table)), data) => match Table::from_data(data) {
                Some(built) => state.send_built(osc, Some(Box::new(built))),
                None => Err(format!("wavetable \"{}\" is damaged", table.name)),
            },
            (Place::Sample, Some(Job::Sample(sample)), TableData::Whole(mut data))
                if !data.is_empty() =>
            {
                let right = data.split_off(data.len() / 2);
                let (rate, left) = (sample.rate as f32, data);
                let built = Sample { rate, left, right };
                state.send(Change::Sample(Some(Box::new(built))))
            }
            (_, Some(Job::Sample(sample)), _) => {
                Err(format!("sample \"{}\" is damaged", sample.name))
            }
            _ => Ok(()),
        };
        state.waiting.remove(&place);
        if sent.is_err() {
            state.empty(place);
        }
        state.hold();
        drop(state);
        self.changed();
        sent
    }

    /// What to draw for an oscillator's imported table, if it has one that is ready.
    pub fn picture(&self, osc: usize) -> Option<Picture> {
        self.state().pictures.get(&osc).cloned()
    }

    pub fn tables(&self) -> BTreeMap<usize, Arc<UserTable>> {
        self.state().now.tables.clone()
    }

    /// Gives the noise a recording, or takes it away.
    pub fn load_sample(&self, sample: Option<UserSample>) -> Result<(), String> {
        self.state().send_sample(sample.map(Arc::new))?;
        self.changed();
        Ok(())
    }

    pub fn sample(&self) -> Option<Arc<UserSample>> {
        self.state().now.sample.clone()
    }

    pub fn routes(&self) -> Vec<Route> {
        self.state().now.routes.clone()
    }

    pub fn lfos(&self) -> Lfos {
        self.state().now.lfos.clone()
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
        self.state().now.fx_order.clone()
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
        tables: BTreeMap<usize, UserTable>,
        sample: Option<UserSample>,
        routes: Vec<Route>,
        lfos: Lfos,
        fx_order: Vec<String>,
    ) -> Vec<String> {
        let tables = tables.into_iter().map(|(osc, t)| (osc, Arc::new(t)));
        self.put_back(Contents {
            tables: tables.collect(),
            sample: sample.map(Arc::new),
            routes,
            lfos,
            fx_order,
        })
    }

    pub fn contents(&self) -> Contents {
        self.state().now.clone()
    }

    /// As `replace`, with what `contents` gave.
    pub fn put_back(&self, contents: Contents) -> Vec<String> {
        let Contents {
            mut tables,
            sample,
            routes,
            lfos,
            fx_order,
        } = contents;
        let mut warnings = self.replace_tables(&mut tables);
        warnings.extend(self.replace_sample(sample));
        warnings.extend(self.replace_routes(routes));
        warnings.extend(self.replace_lfos(lfos));
        warnings.extend(self.replace_order(fx_order));
        warnings
    }

    fn replace_tables(&self, wanted: &mut BTreeMap<usize, Arc<UserTable>>) -> Vec<String> {
        let mut state = self.state();
        let mut slots: Vec<usize> = state
            .now
            .tables
            .keys()
            .chain(wanted.keys())
            .copied()
            .collect();
        slots.sort_unstable();
        slots.dedup();
        let mut warnings = Vec::new();
        for osc in slots {
            let table = wanted.remove(&osc);
            if state.now.tables.get(&osc) != table.as_ref() {
                warnings.extend(state.send_table(osc, table).err());
                self.changed();
            }
        }
        warnings
    }

    fn replace_sample(&self, sample: Option<Arc<UserSample>>) -> Vec<String> {
        let mut state = self.state();
        if state.now.sample == sample {
            return Vec::new();
        }
        let warnings = state.send_sample(sample).err().into_iter().collect();
        self.changed();
        warnings
    }

    fn replace_routes(&self, routes: Vec<Route>) -> Vec<String> {
        let mut state = self.state();
        if state.now.routes == routes {
            return Vec::new();
        }
        let warnings = state.send_routes(routes).unwrap_or_else(|e| vec![e]);
        self.changed();
        warnings
    }

    fn replace_lfos(&self, mut wanted: Lfos) -> Vec<String> {
        let mut state = self.state();
        let mut names: Vec<String> = state
            .now
            .lfos
            .keys()
            .chain(wanted.keys())
            .cloned()
            .collect();
        names.sort_unstable();
        names.dedup();
        let mut warnings = Vec::new();
        for name in names {
            let points = wanted.remove(&name);
            if state.now.lfos.get(&name) != points.as_ref() {
                warnings.extend(state.send_lfo(&name, points).err());
                self.changed();
            }
        }
        warnings
    }

    fn replace_order(&self, names: Vec<String>) -> Vec<String> {
        let mut state = self.state();
        let before = state.now.fx_order.clone();
        let warnings = state.send_order(names).unwrap_or_else(|e| vec![e]);
        if state.now.fx_order != before {
            self.changed();
        }
        warnings
    }

    /// Sends everything again, for an audio side that may have missed some.
    pub fn resend(&self) {
        let mut state = self.state();
        // It all worked before, so only a full queue could stop it.
        for (osc, table) in state.now.tables.clone() {
            let _ = state.send_table(osc, Some(table));
        }
        let sample = state.now.sample.clone();
        let _ = state.send_sample(sample);
        let routes = state.now.routes.clone();
        let _ = state.send_routes(routes);
        for (name, points) in state.now.lfos.clone() {
            let _ = state.send_lfo(&name, Some(points));
        }
        let order = state.now.fx_order.clone();
        let _ = state.send_order(order);
    }

    /// The tables, routes, shapes, effect order and sample, each as text for storing in a Live set.
    pub fn to_json(&self) -> [String; 5] {
        let now = self.contents();
        let tables = now.tables.iter().map(|(osc, table)| (osc, &**table));
        [
            serde_json::to_string(&tables.collect::<BTreeMap<_, _>>()),
            serde_json::to_string(&now.routes),
            serde_json::to_string(&now.lfos),
            serde_json::to_string(&now.fx_order),
            serde_json::to_string(&now.sample.as_deref()),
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

        let mut slots = self.heads.iter();
        engine.playheads(|voice, source, at| {
            if let Some(slot) = slots.next() {
                let head = Head {
                    source,
                    voice: voice as u8,
                    at,
                };
                slot.store(head.pack(), Ordering::Relaxed);
            }
        });
        for slot in slots {
            slot.store(0, Ordering::Relaxed);
        }
    }

    /// Whether to leave everything as it is for now, parameters too, because something that goes
    /// with them is still being unpacked elsewhere. Real-time safe.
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
    fn playheads_are_published_newest_first_and_cleared() {
        let (extras, audio) = extras();
        let mut engine = Engine::new(tern_engine::EngineConfig { seed: 1 });
        engine.prepare(48_000.0);
        let set = |engine: &mut Engine, id: &str, value: f32| {
            engine.set_param(tern_engine::layout().index_of(id).unwrap(), value);
        };
        set(&mut engine, "env1.attack", 1.0);
        set(&mut engine, "env1.release", 0.001);
        let play = |engine: &mut Engine| {
            let (mut left, mut right) = ([0.0; 4800], [0.0; 4800]);
            engine.process([&mut left, &mut right], &[], &Default::default());
        };
        for note in [60, 64] {
            engine.handle(tern_engine::Event::NoteOn {
                note,
                velocity: 1.0,
            });
            play(&mut engine);
        }
        audio.publish(&engine);
        let heads = extras.playheads();
        // Only envelope 1: nothing takes from the others, so they are not running.
        assert_eq!(heads.len(), 2);
        assert!(heads.iter().all(|h| {
            h.source
                == tern_engine::modulation::sources()
                    .iter()
                    .position(|name| *name == "env1")
                    .unwrap()
        }));
        assert_eq!([heads[0].at.stage, heads[1].at.stage], [1, 1]);
        // A tenth and a fifth of the way up.
        assert!((heads[0].at.progress - 0.1).abs() < 0.001);
        assert!((heads[1].at.progress - 0.2).abs() < 0.001);
        assert!((heads[1].at.level - 0.2).abs() < 0.001);
        assert_ne!(heads[0].voice, heads[1].voice);

        engine.handle(tern_engine::Event::AllNotesOff);
        play(&mut engine);
        audio.publish(&engine);
        assert!(extras.playheads().is_empty());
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
        assert!(extras.set_fx_order(vec!["nothing".into()]).is_err());
        assert_eq!(extras.routes(), vec![route("env2")]);
        assert_eq!(extras.version(), before);
    }
}
