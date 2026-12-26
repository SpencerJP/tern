use std::{
    collections::{BTreeSet, HashSet},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use tern_engine::{
    FrameEdit, FxOrder, Patch, Route, UserTable, harmonics, layout, modulation,
    modules::{filter, osc},
    patch::table_slot,
};
use tern_protocol::{
    Command, InstanceInfo, LfoInfo, LiveValue, ParamInfo, PlayheadInfo, Request, RouteInfo,
    ServerMessage, TableEdit,
};

use crate::{
    Extras, Head,
    extras::Contents,
    history::{Edit, Group, History},
    presets::{self, Store},
};

/// Longest patch name accepted, in characters.
pub const MAX_NAME: usize = 64;

/// What a session controls. Never called from the audio thread.
pub trait Target: Send + Sync + 'static {
    fn params(&self) -> Vec<ParamInfo>;
    fn value(&self, id: &str) -> Option<f32>;
    /// Returns a note for the caller when the change worked, but with a limitation.
    fn set(&self, id: &str, value: f32) -> Result<Option<String>, String>;
    fn gesture(&self, id: &str, begin: bool) -> Result<(), String>;
    fn patch_name(&self) -> String;
    fn rename(&self, name: &str);
    /// The wavetables, modulation and LFO shapes, if this instance has them.
    fn extras(&self) -> Option<&Extras> {
        None
    }
    /// A velocity starts the note, `None` ends it. Hosts that send their own notes keep this.
    fn note(&self, _note: u8, _velocity: Option<f32>) -> Result<(), String> {
        Err("this instance takes no notes; play it from its host, or run `tern serve`".into())
    }
    /// A keyboard's wheels and aftertouch, refused as notes are.
    fn control(&self, _event: tern_engine::Event) -> Result<(), String> {
        Err("this instance takes no notes; play it from its host, or run `tern serve`".into())
    }
}

/// Whether a command can leave the sound different.
pub fn edits(command: &Command) -> bool {
    use Command::*;
    !matches!(
        command,
        Describe
            | Get { .. }
            | GestureBegin { .. }
            | GestureEnd { .. }
            | NoteOn { .. }
            | NoteOff { .. }
            | Bend { .. }
            | Wheel { .. }
            | Pressure { .. }
            | ListPresets
            | DeletePreset { .. }
            | ViewFrame { .. }
            | ViewTable { .. }
            | ViewFilter { .. }
    )
}

/// One synth as its clients see it: what they ask of it, and what they are told. The host brings
/// the connections, the clock and somewhere to keep presets.
pub struct Session {
    info: InstanceInfo,
    target: Arc<dyn Target>,
    /// Shared by every client, like the sound itself.
    history: Mutex<History>,
    /// Tells one gesture from another.
    serial: AtomicU64,
    presets: Option<Box<dyn Store>>,
}

/// What one client has started and not yet ended, and what it has last been told.
pub struct Connection {
    gestures: HashSet<String>,
    /// Everything edited while any gesture lasts is one step to undo.
    group: Option<u64>,
    notes: BTreeSet<u8>,
    params: Vec<ParamInfo>,
    name: String,
    version: u64,
    history: (bool, bool),
    live: Vec<(usize, f32)>,
    heads: Vec<Head>,
}

impl Session {
    /// Without `presets`, the preset commands say there is nowhere to keep them.
    pub fn new(
        info: InstanceInfo,
        target: Arc<dyn Target>,
        presets: Option<Box<dyn Store>>,
    ) -> Self {
        Self {
            info,
            target,
            history: Mutex::default(),
            serial: AtomicU64::new(0),
            presets,
        }
    }

    fn history(&self) -> MutexGuard<'_, History> {
        self.history.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn version(&self) -> u64 {
        self.target.extras().map_or(0, Extras::version)
    }

    /// Call when a client arrives, and hand the result back with everything about it.
    pub fn connect(&self) -> Connection {
        Connection {
            gestures: HashSet::new(),
            group: None,
            notes: BTreeSet::new(),
            params: self.target.params(),
            name: self.target.patch_name(),
            version: self.version(),
            history: (false, false),
            live: Vec::new(),
            heads: Vec::new(),
        }
    }

    /// Does what a client's message asks, and gives the reply to send it. `now` counts from any
    /// fixed moment.
    pub fn receive(&self, client: &mut Connection, text: &str, now: Duration) -> ServerMessage {
        let request = match tern_engine::parse_json::<Request>(text) {
            Ok(request) => request,
            Err(e) => {
                return ServerMessage::Error {
                    seq: 0,
                    message: format!("bad request: {e}"),
                };
            }
        };
        match &request.command {
            Command::GestureBegin { id } => client.gestures.insert(id.clone()),
            Command::GestureEnd { id } => client.gestures.remove(id),
            Command::NoteOn { note, .. } if *note <= 127 => client.notes.insert(*note),
            Command::NoteOff { note } => client.notes.remove(note),
            _ => false,
        };
        if client.gestures.is_empty() {
            client.group = None;
        } else if client.group.is_none() {
            client.group = Some(self.serial.fetch_add(1, Ordering::Relaxed));
        }
        handle(self, request, client.group, now)
    }

    /// What has happened since this client last asked, to send it in this order. Polling catches
    /// every source of change: host automation, other clients, state loads.
    pub fn changes(&self, client: &mut Connection) -> Vec<ServerMessage> {
        let mut news = Vec::new();
        // Read first and told last, so a client hears of a change before it can be undone.
        let history = self.history().available();
        let name = self.target.patch_name();
        if name != client.name {
            client.name.clone_from(&name);
            news.push(ServerMessage::Patch { name });
        }
        if self.version() != client.version {
            client.version = self.version();
            let (routes, lfos) = modulation_of(self);
            news.push(ServerMessage::Modulation {
                routes,
                lfos,
                fx_order: fx_order_of(self),
            });
        }
        for param in &mut client.params {
            let Some(value) = self.target.value(&param.id) else {
                continue;
            };
            if value != param.value {
                param.value = value;
                news.push(ServerMessage::Changed {
                    id: param.id.clone(),
                    value,
                });
            }
        }
        let live = self.target.extras().map(Extras::live).unwrap_or_default();
        if live != client.live {
            client.live = live;
            let values = client.live.iter().filter_map(|(index, value)| {
                let id = layout().params.get(*index)?.id.clone();
                Some(LiveValue { id, value: *value })
            });
            news.push(ServerMessage::Live {
                values: values.collect(),
            });
        }
        let heads = self.target.extras().map(Extras::playheads);
        let heads = heads.unwrap_or_default();
        if heads != client.heads {
            client.heads = heads;
            let sources = modulation::sources();
            let heads = client.heads.iter().filter_map(|head| {
                Some(PlayheadInfo {
                    source: sources.get(head.source)?.to_string(),
                    voice: head.voice,
                    stage: head.at.stage,
                    progress: head.at.progress,
                    level: head.at.level,
                })
            });
            news.push(ServerMessage::Playheads {
                heads: heads.collect(),
            });
        }
        if history != client.history {
            client.history = history;
            let (undo, redo) = history;
            news.push(ServerMessage::History { undo, redo });
        }
        news
    }

    /// A client that vanished must not leave a note ringing, or the host waiting for an edit's
    /// end.
    pub fn disconnect(&self, client: Connection) {
        for note in client.notes {
            let _ = self.target.note(note, None);
        }
        for id in client.gestures {
            let _ = self.target.gesture(&id, false);
        }
    }
}

fn modulation_of(session: &Session) -> (Vec<RouteInfo>, Vec<LfoInfo>) {
    let Some(extras) = session.target.extras() else {
        return Default::default();
    };
    let routes = extras.routes().into_iter().map(|r| RouteInfo {
        src: r.src,
        dst: r.dst,
        amount: r.amount,
        bipolar: r.bipolar,
        via: r.via,
    });
    let lfos = extras.lfos().into_iter();
    (
        routes.collect(),
        lfos.map(|(lfo, points)| LfoInfo { lfo, points }).collect(),
    )
}

/// Every effect in the order it runs.
fn fx_order_of(session: &Session) -> Vec<String> {
    let moved = session.target.extras().map(Extras::fx_order);
    let (order, _) = FxOrder::from_names(&moved.unwrap_or_default());
    order.names().into_iter().map(str::to_owned).collect()
}

fn extras_of(session: &Session) -> Result<&Extras, String> {
    let missing = || "this instance has no wavetables or modulation".to_owned();
    session.target.extras().ok_or_else(missing)
}

/// The sound as a patch: parameters, and whatever else the instance has.
pub fn capture(target: &dyn Target, name: &str) -> Patch {
    let params = layout().params.iter();
    let values: Vec<f32> = params
        .map(|p| target.value(&p.id).unwrap_or(p.default))
        .collect();
    let mut patch = Patch::from_values(name, &values);
    if let Some(extras) = target.extras() {
        for (osc, table) in extras.tables() {
            patch.set_table(osc, &table);
        }
        patch.set_sample(extras.sample().as_deref());
        patch.set_routes(&extras.routes());
        patch.set_lfos(&extras.lfos());
        patch.set_fx_order(&extras.fx_order());
    }
    patch
}

/// What a command is about to change.
enum Watch {
    Param(String, f32, f32),
    Extras(Contents),
    /// A whole patch: the parameters, extras and name.
    All(Vec<(String, f32)>, Option<Contents>, String),
}

/// Notes what `command` may change, and which earlier edits it belongs with.
fn watch(session: &Session, command: &Command) -> Option<(Watch, Group)> {
    let target = &session.target;
    let alone = || Group::Gesture(session.serial.fetch_add(1, Ordering::Relaxed));
    let kind = |name: String| Group::Kind(name);
    let extras = || target.extras().map(|e| Watch::Extras(e.contents()));
    Some(match command {
        Command::Set { id, value } => {
            let before = target.value(id)?;
            (Watch::Param(id.clone(), before, *value), kind(id.clone()))
        }
        // Slider drags join; adding or removing a route is its own step.
        Command::SetRoutes { routes } => {
            let same = target.extras()?.routes().len() == routes.len();
            let group = if same { kind("mod".into()) } else { alone() };
            (extras()?, group)
        }
        Command::SetLfo { .. } | Command::SetFxOrder { .. } | Command::LoadWavetable { .. } => {
            (extras()?, alone())
        }
        Command::LoadPreset { .. } | Command::EditWavetable { .. } => {
            let params = layout().params.iter();
            let values = params
                .filter_map(|p| Some((p.id.clone(), target.value(&p.id)?)))
                .collect();
            let extras = target.extras().map(Extras::contents);
            (Watch::All(values, extras, target.patch_name()), alone())
        }
        _ => return None,
    })
}

/// The difference between what `watch` saw and what there is now.
fn edit_since(session: &Session, watch: Watch) -> Edit {
    let target = &session.target;
    let extras_now = |before: Contents| {
        let now = target.extras()?.contents();
        (now != before).then(|| Box::new((before, now)))
    };
    let mut edit = Edit::default();
    match watch {
        // A plugin applies the value a moment later, so it is taken from the command.
        Watch::Param(id, before, after) => {
            edit.params.insert(id, (before, after));
        }
        Watch::Extras(before) => edit.extras = extras_now(before),
        Watch::All(values, extras, name) => {
            // Filled in from the patch that was loaded, for the same reason.
            edit.params = values.into_iter().map(|(id, v)| (id, (v, v))).collect();
            edit.extras = extras.and_then(extras_now);
            edit.name = Some((name, target.patch_name()));
        }
    }
    edit
}

/// Sets a value as one whole edit of the host's.
fn set_whole(target: &dyn Target, id: &str, value: f32) -> Result<(), String> {
    target.gesture(id, true)?;
    let set = target.set(id, value);
    target.gesture(id, false)?;
    set.map(drop)
}

/// Puts the sound back to one side of an edit.
fn restore(session: &Session, edit: &Edit, redo: bool) -> Vec<String> {
    let target = &session.target;
    let mut problems = Vec::new();
    // Extras first: an Imported oscillator needs its table.
    if let (Some(both), Some(extras)) = (&edit.extras, target.extras()) {
        let side = if redo { &both.1 } else { &both.0 };
        problems.extend(extras.put_back(side.clone()));
    }
    for (id, &(before, after)) in &edit.params {
        if before != after {
            let value = if redo { after } else { before };
            problems.extend(set_whole(target.as_ref(), id, value).err());
        }
    }
    if let Some((before, after)) = &edit.name {
        target.rename(if redo { after } else { before });
    }
    problems
}

fn note_of(mut problems: Vec<String>) -> Option<String> {
    problems.dedup();
    (!problems.is_empty()).then(|| problems.join("; "))
}

fn presets_of(session: &Session) -> Result<&dyn Store, String> {
    let missing = || "there is no home folder to keep presets in".to_owned();
    session.presets.as_deref().ok_or_else(missing)
}

/// Each parameter a patch sets, and what of it could not be used.
type Loaded = (Vec<(String, f32)>, Vec<String>);

fn load_preset(session: &Session, name: &str) -> Result<Loaded, String> {
    let text = presets::read(presets_of(session)?, name)?;
    let (patch, mut problems) = Patch::parse(&text)?;
    let (values, more) = patch.values();
    problems.extend(more);
    let (tables, more) = patch.tables();
    problems.extend(more);
    let (sample, more) = patch.sample();
    problems.extend(more);
    let (routes, more) = patch.routes();
    problems.extend(more);
    let (lfos, more) = patch.lfos();
    problems.extend(more);
    let (order, more) = patch.fx_order();
    problems.extend(more);
    let target = &session.target;
    if let Some(extras) = target.extras() {
        problems.extend(extras.replace(tables.into_iter().collect(), sample, routes, lfos, order));
    }
    let mut wanted = Vec::new();
    for (param, value) in layout().params.iter().zip(values) {
        let Some(now) = target.value(&param.id) else {
            continue;
        };
        wanted.push((param.id.clone(), value));
        if now != value {
            problems.extend(set_whole(target.as_ref(), &param.id, value).err());
        }
    }
    // The file's name is what the preset is called.
    target.rename(if name.eq_ignore_ascii_case(presets::INIT) {
        presets::INIT
    } else {
        name
    });
    Ok((wanted, problems))
}

/// The table an oscillator plays, as one that can be edited, with its place.
fn editable(session: &Session, slot: &str) -> Result<(usize, UserTable), String> {
    let number = table_slot(slot)
        .ok_or_else(|| format!("\"{slot}\" takes no wavetable; use osc1, osc2 or osc3"))?;
    let value = |id: &str| session.target.value(&format!("{slot}.{id}")).unwrap_or(0.0);
    let kind = value("type");
    if kind as usize == imported_type() {
        let found = extras_of(session)?.tables().remove(&number);
        return found
            .map(|table| (number, UserTable::clone(&table)))
            .ok_or_else(|| format!("{slot} has no imported wavetable yet"));
    }
    let samples = osc::built_in(kind, value("basic.shape"), value("wt.table"));
    Ok((number, UserTable::from_samples("edited", &samples)?))
}

fn imported_type() -> usize {
    osc::TYPES
        .iter()
        .position(|t| *t == "Imported")
        .unwrap_or(0)
}

fn edit_table(session: &Session, slot: &str, edit: TableEdit) -> Result<(), String> {
    let at = |frame: u32| frame as usize;
    let edit = match edit {
        TableEdit::Draw { frame, points } => FrameEdit::Draw {
            frame: at(frame),
            points,
        },
        TableEdit::Harmonics { frame, levels } => FrameEdit::Harmonics {
            frame: at(frame),
            levels,
        },
        TableEdit::Copy { frame } => FrameEdit::Copy { frame: at(frame) },
        TableEdit::Remove { frame } => FrameEdit::Remove { frame: at(frame) },
        TableEdit::Morph { count } => FrameEdit::Morph { count: at(count) },
    };
    let (number, table) = editable(session, slot)?;
    extras_of(session)?.load_table(number, Some(table.edited(&edit)?))?;
    let kind = format!("{slot}.type");
    let imported = imported_type() as f32;
    if session.target.value(&kind) != Some(imported) {
        set_whole(session.target.as_ref(), &kind, imported)?;
    }
    Ok(())
}

/// Enough of a cycle to draw on, and its first harmonics.
fn view_frame(
    session: &Session,
    seq: u32,
    slot: String,
    frame: u32,
) -> Result<ServerMessage, String> {
    const POINTS: usize = 256;
    const HARMONICS: usize = 32;
    let (_, table) = editable(session, &slot)?;
    let frames = table.frames()?;
    let frame = (frame as usize).min(frames.len().saturating_sub(1));
    let cycle = frames.get(frame).ok_or("the table is empty")?;
    Ok(ServerMessage::Frame {
        seq,
        osc: slot,
        frame: frame as u32,
        count: frames.len() as u32,
        samples: cycle
            .iter()
            .step_by(cycle.len() / POINTS)
            .copied()
            .collect(),
        harmonics: harmonics(cycle, HARMONICS),
    })
}

fn view_table(session: &Session, seq: u32, slot: String) -> Result<ServerMessage, String> {
    let number = table_slot(&slot).ok_or_else(|| format!("\"{slot}\" has no wavetable"))?;
    let value = |id: &str| session.target.value(&format!("{slot}.{id}")).unwrap_or(0.0);
    let kind = value("type");
    let frames = if kind as usize == imported_type() {
        let extras = session.target.extras();
        extras.and_then(|e| e.picture(number)).unwrap_or_default()
    } else {
        osc::preview(kind, value("basic.shape"), value("wt.table"))
    };
    Ok(ServerMessage::Table {
        seq,
        osc: slot,
        frames,
    })
}

fn view_filter(session: &Session, seq: u32, slot: String) -> Result<ServerMessage, String> {
    // Where modulation has a control while a note sounds, and otherwise where it is set.
    let live = session
        .target
        .extras()
        .map(Extras::live)
        .unwrap_or_default();
    let value = |id: &str| {
        let id = format!("{slot}.{id}");
        let index = layout().index_of(&id);
        let moved = live.iter().find(|(at, _)| Some(*at) == index);
        moved.map(|m| m.1).or_else(|| session.target.value(&id))
    };
    let (Some(kind), Some(cutoff)) = (value("type"), value("cutoff")) else {
        return Err(format!("\"{slot}\" is not a filter"));
    };
    let db = filter::response(
        kind,
        cutoff,
        value("resonance").unwrap_or(0.0),
        value("character").unwrap_or(50.0),
        value("mix").unwrap_or(100.0),
    );
    Ok(ServerMessage::Response {
        seq,
        filter: slot,
        db,
    })
}

/// Does what a request asks, and remembers it if it can be undone.
fn handle(session: &Session, request: Request, group: Option<u64>, now: Duration) -> ServerMessage {
    // A preset is noted here but recorded where it is loaded, which knows the new values.
    let preset = matches!(request.command, Command::LoadPreset { .. });
    let watched = watch(session, &request.command);
    if preset {
        return perform(session, request, watched, now);
    }
    let reply = perform(session, request, None, now);
    if let (Some((watch, kind)), ServerMessage::Ok { .. }) = (watched, &reply) {
        let group = group.map_or(kind, Group::Gesture);
        let edit = edit_since(session, watch);
        session.history().record(edit, group, now);
    }
    reply
}

fn perform(
    session: &Session,
    request: Request,
    watched: Option<(Watch, Group)>,
    now: Duration,
) -> ServerMessage {
    let seq = request.seq;
    let target = &session.target;
    let result = match request.command {
        Command::Undo | Command::Redo => {
            let redo = request.command == Command::Redo;
            // Held while restoring, so two clients cannot undo over each other.
            let mut history = session.history();
            let step = if redo { history.redo() } else { history.undo() };
            let note = match step {
                Some(edit) => note_of(restore(session, &edit, redo)),
                None => Some(format!("nothing to {}", if redo { "redo" } else { "undo" })),
            };
            Ok(ServerMessage::Ok { seq, note })
        }
        Command::ListPresets => presets_of(session).map(|folder| ServerMessage::Presets {
            seq,
            names: presets::list(folder),
            tags: presets::tags(folder),
            built_in: presets::built_in(folder),
        }),
        Command::SavePreset { name, tags } => presets_of(session)
            .and_then(|folder| {
                let mut patch = capture(target.as_ref(), &name);
                let kept = || {
                    let text = presets::read(folder, &name).ok()?;
                    Some(Patch::parse(&text).ok()?.0.tags())
                };
                patch.set_tags(&tags.or_else(kept).unwrap_or_default());
                presets::write(folder, &name, &patch.to_json())
            })
            .map(|_| {
                target.rename(&name);
                ServerMessage::Ok { seq, note: None }
            }),
        Command::LoadPreset { name } => load_preset(session, &name).map(|(wanted, problems)| {
            if let Some((watch, group)) = watched {
                let mut edit = edit_since(session, watch);
                for (id, value) in wanted {
                    if let Some(both) = edit.params.get_mut(&id) {
                        both.1 = value;
                    }
                }
                edit.params.retain(|_, (before, after)| before != after);
                session.history().record(edit, group, now);
            }
            let note = note_of(problems);
            ServerMessage::Ok { seq, note }
        }),
        Command::DeletePreset { name } => presets_of(session)
            .and_then(|folder| presets::remove(folder, &name))
            .map(|_| ServerMessage::Ok { seq, note: None }),
        Command::ViewTable { osc } => view_table(session, seq, osc),
        Command::ViewFilter { filter } => view_filter(session, seq, filter),
        Command::Describe => {
            let (routes, lfos) = modulation_of(session);
            Ok(ServerMessage::Described {
                seq,
                instance: session.info.clone(),
                params: target.params(),
                patch: target.patch_name(),
                routes,
                lfos,
                fx_order: fx_order_of(session),
                sources: modulation::sources().to_vec(),
            })
        }
        Command::SetRoutes { routes } => {
            let routes = routes.into_iter().map(|r| Route {
                src: r.src,
                dst: r.dst,
                amount: r.amount,
                bipolar: r.bipolar,
                via: r.via,
            });
            extras_of(session)
                .and_then(|extras| extras.set_routes(routes.collect()))
                .map(|_| ServerMessage::Ok { seq, note: None })
        }
        Command::SetLfo { lfo, points } => extras_of(session)
            .and_then(|extras| extras.set_lfo(&lfo, points))
            .map(|_| ServerMessage::Ok { seq, note: None }),
        Command::SetFxOrder { order } => extras_of(session)
            .and_then(|extras| extras.set_fx_order(order))
            .map(|_| ServerMessage::Ok { seq, note: None }),
        Command::Rename { name } if name.chars().count() > MAX_NAME => {
            Err(format!("a patch name has at most {MAX_NAME} characters"))
        }
        Command::Rename { name } => {
            target.rename(&name);
            Ok(ServerMessage::Ok { seq, note: None })
        }
        Command::NoteOn { note, velocity } if note > 127 || !(0.0..=1.0).contains(&velocity) => {
            Err("a note is 0 to 127, with a velocity from 0 to 1".into())
        }
        Command::NoteOn { note, velocity } => target
            .note(note, Some(velocity))
            .map(|_| ServerMessage::Ok { seq, note: None }),
        Command::NoteOff { note } => target
            .note(note, None)
            .map(|_| ServerMessage::Ok { seq, note: None }),
        Command::Bend { value } if !(-1.0..=1.0).contains(&value) => {
            Err("the pitch wheel goes from -1 to 1".into())
        }
        Command::Wheel { value } | Command::Pressure { value } if !(0.0..=1.0).contains(&value) => {
            Err("a wheel or aftertouch goes from 0 to 1".into())
        }
        Command::Bend { value } => target
            .control(tern_engine::Event::PitchBend { value })
            .map(|_| ServerMessage::Ok { seq, note: None }),
        Command::Wheel { value } => target
            .control(tern_engine::Event::ModWheel { value })
            .map(|_| ServerMessage::Ok { seq, note: None }),
        Command::Pressure { value } => target
            .control(tern_engine::Event::Aftertouch { value })
            .map(|_| ServerMessage::Ok { seq, note: None }),
        Command::LoadWavetable { osc, name, data } => match table_slot(&osc) {
            Some(slot) => {
                let table = data.map(|data| UserTable { name, data });
                extras_of(session)
                    .and_then(|extras| extras.load_table(slot, table))
                    .map(|_| ServerMessage::Ok { seq, note: None })
            }
            None => Err(format!(
                "\"{osc}\" takes no wavetable; use osc1, osc2 or osc3"
            )),
        },
        Command::EditWavetable { osc, edit } => {
            edit_table(session, &osc, edit).map(|_| ServerMessage::Ok { seq, note: None })
        }
        Command::ViewFrame { osc, frame } => view_frame(session, seq, osc, frame),
        Command::Get { id } => match target.value(&id) {
            Some(value) => Ok(ServerMessage::Value { seq, id, value }),
            None => Err(unknown(session, &id)),
        },
        Command::Set { id, .. } | Command::GestureBegin { id } | Command::GestureEnd { id }
            if target.value(&id).is_none() =>
        {
            Err(unknown(session, &id))
        }
        Command::Set { id, value } => target
            .set(&id, value)
            .map(|note| ServerMessage::Ok { seq, note }),
        Command::GestureBegin { id } => target
            .gesture(&id, true)
            .map(|_| ServerMessage::Ok { seq, note: None }),
        Command::GestureEnd { id } => target
            .gesture(&id, false)
            .map(|_| ServerMessage::Ok { seq, note: None }),
    };
    result.unwrap_or_else(|message| ServerMessage::Error { seq, message })
}

fn unknown(session: &Session, id: &str) -> String {
    let params = session.target.params();
    match nearest(id, params.iter().map(|p| p.id.as_str())) {
        Some(best) => format!("unknown param \"{id}\"; did you mean \"{best}\"?"),
        None => format!("unknown param \"{id}\"; run `tern describe` for the list"),
    }
}

/// The closest known name to a mistyped one, if any is close.
pub fn nearest<'a>(wanted: &str, known: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let ranked = known.map(|name| (edit_distance(name, wanted), name));
    ranked
        .min()
        .filter(|(distance, _)| *distance <= 3)
        .map(|(_, name)| name)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let substitute = diagonal + usize::from(ca != *cb);
            diagonal = row[j + 1];
            row[j + 1] = substitute.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}
