use std::{
    collections::{BTreeSet, HashSet},
    io,
    net::{IpAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use tern_engine::{
    FrameEdit, FxOrder, Patch, Route, UserTable, harmonics, layout, modulation,
    modules::{filter, osc},
    patch::table_slot,
};
use tern_protocol::{
    Command, InstanceInfo, LfoInfo, LiveValue, ParamInfo, Request, RouteInfo, ServerMessage,
    TableEdit,
};
use tungstenite::{
    Message, WebSocket,
    handshake::server::{ErrorResponse, Request as HttpRequest, Response},
    http::StatusCode,
};

use crate::{
    Extras, InstanceFile,
    history::{Edit, ExtrasText, Group, History},
    presets,
};

/// How often each connection checks for value changes. Also bounds how long shutdown takes.
const POLL: Duration = Duration::from_millis(16);

/// Longest patch name accepted, in characters.
pub const MAX_NAME: usize = 64;

const ACCEPT_THREAD: &str = "tern-control";
const CLIENT_THREAD: &str = "tern-client";

/// What the server controls. Called from server threads, never from the audio thread.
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
}

/// Where to listen. The default is a free port and a new token.
#[derive(Default)]
pub struct Listen {
    pub port: u16,
    pub token: Option<String>,
    /// Where presets are kept, if not `~/.tern/presets`.
    pub presets: Option<PathBuf>,
    /// Also serve other devices on the local network. Off unless asked for.
    pub lan: bool,
}

/// Stops and joins all its threads when dropped. That matters in a plugin: a thread that
/// outlives the DLL crashes the host.
pub struct Server {
    file: InstanceFile,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(info: InstanceInfo, target: Arc<dyn Target>) -> io::Result<Self> {
        Self::start_on(info, target, Listen::default())
    }

    pub fn start_on(
        info: InstanceInfo,
        target: Arc<dyn Target>,
        listen: Listen,
    ) -> io::Result<Self> {
        let host = if listen.lan { "0.0.0.0" } else { "127.0.0.1" };
        let listener = TcpListener::bind((host, listen.port))?;
        listener.set_nonblocking(true)?;
        let mut file = InstanceFile {
            port: listener.local_addr()?.port(),
            pid: std::process::id(),
            token: match listen.token {
                Some(token) => token,
                None => random_token()?,
            },
            info,
        };
        file.claim()?;
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Shared {
            token: file.token.clone(),
            info: file.info.clone(),
            stop: stop.clone(),
            target,
            lan: listen.lan,
            history: Mutex::default(),
            serial: AtomicU64::new(0),
            presets: listen.presets.or_else(presets::default_folder),
        });
        let thread = thread::Builder::new()
            .name(ACCEPT_THREAD.into())
            .spawn(move || accept_loop(listener, shared))?;
        Ok(Self {
            file,
            stop,
            thread: Some(thread),
        })
    }

    pub fn instance(&self) -> &InstanceFile {
        &self.file
    }

    pub fn url(&self) -> String {
        format!(
            "ws://127.0.0.1:{}/?token={}",
            self.file.port, self.file.token
        )
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.file.remove();
        self.stop.store(true, Ordering::Relaxed);
        // If one of our own threads runs this, joining would wait for itself forever.
        let on_own_thread = thread::current()
            .name()
            .is_some_and(|name| name == ACCEPT_THREAD || name == CLIENT_THREAD);
        if let Some(thread) = self.thread.take().filter(|_| !on_own_thread) {
            let _ = thread.join();
        }
    }
}

struct Shared {
    token: String,
    info: InstanceInfo,
    stop: Arc<AtomicBool>,
    target: Arc<dyn Target>,
    lan: bool,
    /// Shared by every client, like the sound itself.
    history: Mutex<History>,
    /// Tells one gesture from another.
    serial: AtomicU64,
    presets: Option<PathBuf>,
}

impl Shared {
    fn history(&self) -> MutexGuard<'_, History> {
        self.history.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn random_token() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    let mut clients: Vec<JoinHandle<()>> = Vec::new();
    while !shared.stop.load(Ordering::Relaxed) {
        clients.retain(|c| !c.is_finished());
        match listener.accept() {
            // Even when listening on every interface, nothing beyond the local network.
            Ok((_, peer)) if !is_nearby(peer.ip()) => {}
            Ok((stream, _)) => {
                let shared = shared.clone();
                let spawned = thread::Builder::new()
                    .name(CLIENT_THREAD.into())
                    .spawn(move || serve_client(stream, &shared));
                clients.extend(spawned);
            }
            Err(_) => thread::sleep(POLL),
        }
    }
    for client in clients {
        let _ = client.join();
    }
}

/// Any web page can try to connect to localhost, so both checks are needed.
#[allow(clippy::result_large_err)] // the error type is fixed by tungstenite
fn authorise(
    token: &str,
    lan: bool,
    request: &HttpRequest,
    response: Response,
) -> Result<Response, ErrorResponse> {
    let token_ok = request.uri().query() == Some(&format!("token={token}"));
    let origin_ok = match request.headers().get("origin") {
        None => true,
        Some(value) => value
            .to_str()
            .is_ok_and(|origin| origin_is_allowed(origin, lan)),
    };
    if token_ok && origin_ok {
        return Ok(response);
    }
    let mut refusal = ErrorResponse::new(Some("wrong token or origin".into()));
    *refusal.status_mut() = StatusCode::FORBIDDEN;
    Err(refusal)
}

/// This computer, or one on the same private network.
fn is_nearby(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(a) => a.is_loopback() || a.is_private() || a.is_link_local(),
        IpAddr::V6(a) => a.is_loopback(),
    }
}

/// Pages from this computer, and with `lan` also pages served from a private address.
fn origin_is_allowed(origin: &str, lan: bool) -> bool {
    let Some(host) = origin.strip_prefix("http://") else {
        return false;
    };
    let host = host.split(':').next().unwrap_or("");
    matches!(host, "localhost" | "127.0.0.1" | "tern.localhost")
        || (lan && host.parse().is_ok_and(is_nearby))
}

fn serve_client(stream: TcpStream, shared: &Shared) {
    // Accepted sockets inherit non-blocking mode on Windows.
    let ready = stream
        .set_nonblocking(false)
        .and_then(|_| stream.set_nodelay(true))
        .and_then(|_| stream.set_read_timeout(Some(Duration::from_millis(500))));
    if ready.is_err() {
        return;
    }
    #[allow(clippy::result_large_err)]
    let check =
        |request: &HttpRequest, response| authorise(&shared.token, shared.lan, request, response);
    let Ok(mut socket) = tungstenite::accept_hdr(stream, check) else {
        return;
    };
    if socket.get_ref().set_read_timeout(Some(POLL)).is_err() {
        return;
    }

    let mut held = Held::default();
    run_client(&mut socket, shared, &mut held);
    // A client that vanished must not leave a note ringing, or the host waiting for an edit's end.
    for note in held.notes {
        let _ = shared.target.note(note, None);
    }
    for id in held.gestures {
        let _ = shared.target.gesture(&id, false);
    }
    let _ = socket.close(None);
    let _ = socket.flush();
}

/// What one client has started and not yet ended.
#[derive(Default)]
struct Held {
    gestures: HashSet<String>,
    /// Everything edited while any gesture lasts is one step to undo.
    group: Option<u64>,
    notes: BTreeSet<u8>,
}

fn run_client(socket: &mut WebSocket<TcpStream>, shared: &Shared, held: &mut Held) {
    let mut known = shared.target.params();
    let mut known_name = shared.target.patch_name();
    let version = || shared.target.extras().map_or(0, Extras::version);
    let mut known_version = version();
    let mut known_history = (false, false);
    let mut known_live = Vec::new();
    while !shared.stop.load(Ordering::Relaxed) {
        match socket.read() {
            Ok(Message::Text(text)) => {
                let reply = match tern_engine::parse_json::<Request>(&text) {
                    Ok(request) => {
                        match &request.command {
                            Command::GestureBegin { id } => held.gestures.insert(id.clone()),
                            Command::GestureEnd { id } => held.gestures.remove(id),
                            Command::NoteOn { note, .. } if *note <= 127 => {
                                held.notes.insert(*note)
                            }
                            Command::NoteOff { note } => held.notes.remove(note),
                            _ => false,
                        };
                        if held.gestures.is_empty() {
                            held.group = None;
                        } else if held.group.is_none() {
                            held.group = Some(shared.serial.fetch_add(1, Ordering::Relaxed));
                        }
                        handle(shared, request, held.group)
                    }
                    Err(e) => ServerMessage::Error {
                        seq: 0,
                        message: format!("bad request: {e}"),
                    },
                };
                if send(socket, &reply).is_err() {
                    return;
                }
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return,
        }
        // Polling catches every source of change: host automation, other clients, state loads.
        // Read first and sent last, so a client hears of a change before it can be undone.
        let history = shared.history().available();
        let name = shared.target.patch_name();
        if name != known_name {
            known_name.clone_from(&name);
            if send(socket, &ServerMessage::Patch { name }).is_err() {
                return;
            }
        }
        if version() != known_version {
            known_version = version();
            let (routes, lfos) = modulation_of(shared);
            let message = ServerMessage::Modulation {
                routes,
                lfos,
                fx_order: fx_order_of(shared),
            };
            if send(socket, &message).is_err() {
                return;
            }
        }
        for param in &mut known {
            let Some(value) = shared.target.value(&param.id) else {
                continue;
            };
            if value != param.value {
                param.value = value;
                let message = ServerMessage::Changed {
                    id: param.id.clone(),
                    value,
                };
                if send(socket, &message).is_err() {
                    return;
                }
            }
        }
        let live = shared.target.extras().map(Extras::live).unwrap_or_default();
        if live != known_live {
            known_live = live;
            let values = known_live.iter().filter_map(|(index, value)| {
                let id = layout().params.get(*index)?.id.clone();
                Some(LiveValue { id, value: *value })
            });
            let message = ServerMessage::Live {
                values: values.collect(),
            };
            if send(socket, &message).is_err() {
                return;
            }
        }
        if history != known_history {
            known_history = history;
            let (undo, redo) = history;
            if send(socket, &ServerMessage::History { undo, redo }).is_err() {
                return;
            }
        }
    }
}

fn send(
    socket: &mut WebSocket<TcpStream>,
    message: &ServerMessage,
) -> Result<(), Box<tungstenite::Error>> {
    let text = serde_json::to_string(message).expect("protocol types always serialise");
    socket.send(Message::text(text)).map_err(Box::new)
}

fn modulation_of(shared: &Shared) -> (Vec<RouteInfo>, Vec<LfoInfo>) {
    let Some(extras) = shared.target.extras() else {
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
fn fx_order_of(shared: &Shared) -> Vec<String> {
    let moved = shared.target.extras().map(Extras::fx_order);
    let (order, _) = FxOrder::from_names(&moved.unwrap_or_default());
    order.names().into_iter().map(str::to_owned).collect()
}

fn extras_of(shared: &Shared) -> Result<&Extras, String> {
    let missing = || "this instance has no wavetables or modulation".to_owned();
    shared.target.extras().ok_or_else(missing)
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
        patch.set_routes(&extras.routes());
        patch.set_lfos(&extras.lfos());
        patch.set_fx_order(&extras.fx_order());
    }
    patch
}

/// What a command is about to change.
enum Watch {
    Param(String, f32, f32),
    Extras(ExtrasText),
    /// A whole patch: the parameters, extras and name.
    All(Vec<(String, f32)>, Option<ExtrasText>, String),
}

/// Notes what `command` may change, and which earlier edits it belongs with.
fn watch(shared: &Shared, command: &Command) -> Option<(Watch, Group)> {
    let target = &shared.target;
    let alone = || Group::Gesture(shared.serial.fetch_add(1, Ordering::Relaxed));
    let kind = |name: String| Group::Kind(name);
    let extras = || target.extras().map(|e| Watch::Extras(e.to_json()));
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
            let extras = target.extras().map(Extras::to_json);
            (Watch::All(values, extras, target.patch_name()), alone())
        }
        _ => return None,
    })
}

/// The difference between what `watch` saw and what there is now.
fn changes(shared: &Shared, watch: Watch) -> Edit {
    let target = &shared.target;
    let extras_now = |before: ExtrasText| {
        let now = target.extras()?.to_json();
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
fn restore(shared: &Shared, edit: &Edit, redo: bool) -> Vec<String> {
    let target = &shared.target;
    let mut problems = Vec::new();
    // Extras first: an Imported oscillator needs its table.
    if let (Some(both), Some(extras)) = (&edit.extras, target.extras()) {
        let side = if redo { &both.1 } else { &both.0 };
        problems.extend(extras.restore(side.each_ref().map(String::as_str)));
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

fn presets_of(shared: &Shared) -> Result<&Path, String> {
    let missing = || "there is no home folder to keep presets in".to_owned();
    shared.presets.as_deref().ok_or_else(missing)
}

/// Each parameter a patch sets, and what of it could not be used.
type Loaded = (Vec<(String, f32)>, Vec<String>);

fn load_preset(shared: &Shared, name: &str) -> Result<Loaded, String> {
    let text = presets::read(presets_of(shared)?, name)?;
    let (patch, mut problems) = Patch::parse(&text)?;
    let (values, more) = patch.values();
    problems.extend(more);
    let (tables, more) = patch.tables();
    problems.extend(more);
    let (routes, more) = patch.routes();
    problems.extend(more);
    let (lfos, more) = patch.lfos();
    problems.extend(more);
    let (order, more) = patch.fx_order();
    problems.extend(more);
    let target = &shared.target;
    if let Some(extras) = target.extras() {
        problems.extend(extras.replace(tables.into_iter().collect(), routes, lfos, order));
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
fn editable(shared: &Shared, slot: &str) -> Result<(usize, UserTable), String> {
    let number = table_slot(slot)
        .ok_or_else(|| format!("\"{slot}\" takes no wavetable; use osc1, osc2 or osc3"))?;
    let value = |id: &str| shared.target.value(&format!("{slot}.{id}")).unwrap_or(0.0);
    let kind = value("type");
    if kind as usize == imported_type() {
        let found = extras_of(shared)?.tables().remove(&number);
        return found
            .map(|table| (number, table))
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

fn edit_table(shared: &Shared, slot: &str, edit: TableEdit) -> Result<(), String> {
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
    let (number, table) = editable(shared, slot)?;
    extras_of(shared)?.load_table(number, Some(table.edited(&edit)?))?;
    let kind = format!("{slot}.type");
    let imported = imported_type() as f32;
    if shared.target.value(&kind) != Some(imported) {
        set_whole(shared.target.as_ref(), &kind, imported)?;
    }
    Ok(())
}

/// Enough of a cycle to draw on, and its first harmonics.
fn view_frame(
    shared: &Shared,
    seq: u32,
    slot: String,
    frame: u32,
) -> Result<ServerMessage, String> {
    const POINTS: usize = 256;
    const HARMONICS: usize = 32;
    let (_, table) = editable(shared, &slot)?;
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

fn view_table(shared: &Shared, seq: u32, slot: String) -> Result<ServerMessage, String> {
    let number = table_slot(&slot).ok_or_else(|| format!("\"{slot}\" has no wavetable"))?;
    let value = |id: &str| shared.target.value(&format!("{slot}.{id}")).unwrap_or(0.0);
    let imported = match shared.target.extras() {
        Some(extras) => match extras.tables().get(&number) {
            Some(table) => Some(table.build()?),
            None => None,
        },
        None => None,
    };
    let frames = osc::preview(
        value("type"),
        value("basic.shape"),
        value("wt.table"),
        imported.as_deref(),
    );
    Ok(ServerMessage::Table {
        seq,
        osc: slot,
        frames,
    })
}

fn view_filter(shared: &Shared, seq: u32, slot: String) -> Result<ServerMessage, String> {
    let value = |id: &str| shared.target.value(&format!("{slot}.{id}"));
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
fn handle(shared: &Shared, request: Request, group: Option<u64>) -> ServerMessage {
    // A preset is noted here but recorded where it is loaded, which knows the new values.
    let preset = matches!(request.command, Command::LoadPreset { .. });
    let watched = watch(shared, &request.command);
    if preset {
        return perform(shared, request, watched);
    }
    let reply = perform(shared, request, None);
    if let (Some((watch, kind)), ServerMessage::Ok { .. }) = (watched, &reply) {
        let group = group.map_or(kind, Group::Gesture);
        let edit = changes(shared, watch);
        shared.history().record(edit, group, Instant::now());
    }
    reply
}

fn perform(shared: &Shared, request: Request, watched: Option<(Watch, Group)>) -> ServerMessage {
    let seq = request.seq;
    let target = &shared.target;
    let result = match request.command {
        Command::Undo | Command::Redo => {
            let redo = request.command == Command::Redo;
            // Held while restoring, so two clients cannot undo over each other.
            let mut history = shared.history();
            let step = if redo { history.redo() } else { history.undo() };
            let note = match step {
                Some(edit) => note_of(restore(shared, &edit, redo)),
                None => Some(format!("nothing to {}", if redo { "redo" } else { "undo" })),
            };
            Ok(ServerMessage::Ok { seq, note })
        }
        Command::ListPresets => presets_of(shared).map(|folder| ServerMessage::Presets {
            seq,
            names: presets::list(folder),
            tags: presets::tags(folder),
            built_in: presets::built_in(folder),
        }),
        Command::SavePreset { name, tags } => presets_of(shared)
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
        Command::LoadPreset { name } => load_preset(shared, &name).map(|(wanted, problems)| {
            if let Some((watch, group)) = watched {
                let mut edit = changes(shared, watch);
                for (id, value) in wanted {
                    if let Some(both) = edit.params.get_mut(&id) {
                        both.1 = value;
                    }
                }
                edit.params.retain(|_, (before, after)| before != after);
                shared.history().record(edit, group, Instant::now());
            }
            let note = note_of(problems);
            ServerMessage::Ok { seq, note }
        }),
        Command::DeletePreset { name } => presets_of(shared)
            .and_then(|folder| presets::remove(folder, &name))
            .map(|_| ServerMessage::Ok { seq, note: None }),
        Command::ViewTable { osc } => view_table(shared, seq, osc),
        Command::ViewFilter { filter } => view_filter(shared, seq, filter),
        Command::Describe => {
            let (routes, lfos) = modulation_of(shared);
            Ok(ServerMessage::Described {
                seq,
                instance: shared.info.clone(),
                params: target.params(),
                patch: target.patch_name(),
                routes,
                lfos,
                fx_order: fx_order_of(shared),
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
            extras_of(shared)
                .and_then(|extras| extras.set_routes(routes.collect()))
                .map(|_| ServerMessage::Ok { seq, note: None })
        }
        Command::SetLfo { lfo, points } => extras_of(shared)
            .and_then(|extras| extras.set_lfo(&lfo, points))
            .map(|_| ServerMessage::Ok { seq, note: None }),
        Command::SetFxOrder { order } => extras_of(shared)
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
        Command::LoadWavetable { osc, name, data } => match table_slot(&osc) {
            Some(slot) => {
                let table = data.map(|data| UserTable { name, data });
                extras_of(shared)
                    .and_then(|extras| extras.load_table(slot, table))
                    .map(|_| ServerMessage::Ok { seq, note: None })
            }
            None => Err(format!(
                "\"{osc}\" takes no wavetable; use osc1, osc2 or osc3"
            )),
        },
        Command::EditWavetable { osc, edit } => {
            edit_table(shared, &osc, edit).map(|_| ServerMessage::Ok { seq, note: None })
        }
        Command::ViewFrame { osc, frame } => view_frame(shared, seq, osc, frame),
        Command::Get { id } => match target.value(&id) {
            Some(value) => Ok(ServerMessage::Value { seq, id, value }),
            None => Err(unknown(shared, &id)),
        },
        Command::Set { id, .. } | Command::GestureBegin { id } | Command::GestureEnd { id }
            if target.value(&id).is_none() =>
        {
            Err(unknown(shared, &id))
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

fn unknown(shared: &Shared, id: &str) -> String {
    let params = shared.target.params();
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

#[cfg(test)]
mod tests {
    use std::{sync::Mutex, time::Instant};

    use super::*;
    use crate::Client;

    const GAIN: &str = "master.gain";

    #[derive(Default)]
    struct Fake(Mutex<f32>, Mutex<String>, Arc<Mutex<Vec<(u8, bool)>>>);

    impl Target for Fake {
        fn params(&self) -> Vec<ParamInfo> {
            vec![ParamInfo {
                id: GAIN.into(),
                name: "Gain".into(),
                min: -60.0,
                max: 6.0,
                default: 0.0,
                unit: "dB".into(),
                value: *self.0.lock().unwrap(),
                choices: Vec::new(),
                skew: 1.0,
                step: 0.0,
                modulatable: true,
            }]
        }
        fn value(&self, id: &str) -> Option<f32> {
            (id == GAIN).then(|| *self.0.lock().unwrap())
        }
        fn set(&self, _: &str, value: f32) -> Result<Option<String>, String> {
            *self.0.lock().unwrap() = value;
            Ok(None)
        }
        fn gesture(&self, _: &str, _: bool) -> Result<(), String> {
            Ok(())
        }
        fn note(&self, note: u8, velocity: Option<f32>) -> Result<(), String> {
            self.2.lock().unwrap().push((note, velocity.is_some()));
            Ok(())
        }
        fn patch_name(&self) -> String {
            self.1.lock().unwrap().clone()
        }
        fn rename(&self, name: &str) {
            *self.1.lock().unwrap() = name.into();
        }
    }

    #[test]
    fn junk_from_a_client_is_refused_and_the_server_carries_on() {
        let server = start("junk");
        let instance = server.instance();
        let stream = std::net::TcpStream::connect(("127.0.0.1", instance.port)).unwrap();
        let url = format!("ws://127.0.0.1:{}/?token={}", instance.port, instance.token);
        let (mut socket, _) = tungstenite::client(url, stream).unwrap();
        const GOOD: &[&str] = &[
            r#"{"seq":1,"type":"set","id":"master.gain","value":-3}"#,
            r#"{"seq":2,"type":"note.on","note":60,"velocity":1}"#,
            r#"{"seq":3,"type":"wavetable.edit","osc":"osc1","edit":{"op":"morph","count":4}}"#,
            r#"{"seq":4,"type":"mod.add","src":"env1","dst":"master.gain","amount":1}"#,
        ];
        let mut random = tern_dsp::Random::new(9);
        let mut any = |n: usize| ((random.next_value() * n as f32) as usize).min(n - 1);
        for round in 0..400 {
            let mut text = GOOD[round % GOOD.len()].to_owned().into_bytes();
            for _ in 0..1 + any(3) {
                let at = any(text.len());
                match any(3) {
                    0 => drop(text.remove(at)),
                    1 => drop(text.splice(at..at, *b"9e99")),
                    _ => text[at] = b' ' + any(95) as u8,
                }
            }
            let text = String::from_utf8_lossy(&text).into_owned();
            socket.send(tungstenite::Message::text(text)).unwrap();
            // Whatever it was, something comes back.
            socket.read().unwrap();
        }
        let huge = r#"{"seq":5,"type":"set","id":"master.gain","value":9e99}"#;
        socket.send(tungstenite::Message::text(huge)).unwrap();
        // Replies and notices from the junk may still be waiting ahead of this one's.
        let mut replies = std::iter::from_fn(|| socket.read().ok()).take(1000);
        assert!(replies.any(|reply| reply.to_string().contains("too big")));
        let mut client = Client::connect(instance).unwrap();
        client.request(Command::Describe).unwrap();
    }

    fn start(name: &str) -> Server {
        Server::start(info(name), Arc::new(Fake::default())).unwrap()
    }

    fn info(name: &str) -> InstanceInfo {
        InstanceInfo {
            id: format!("test-{name}-{}", std::process::id()),
            product: "Test".into(),
            version: "0".into(),
            branch: String::new(),
            commit: String::new(),
            worktree: String::new(),
        }
    }

    #[test]
    fn notes_held_by_a_vanished_client_are_released() {
        let target = Arc::new(Fake::default());
        let notes = target.2.clone();
        let server = Server::start(info("notes"), target).unwrap();
        let mut client = Client::connect(server.instance()).unwrap();
        for note in [60, 64] {
            let on = Command::NoteOn {
                note,
                velocity: 0.5,
            };
            client.request(on).unwrap();
        }
        client.request(Command::NoteOff { note: 60 }).unwrap();
        let too_high = Command::NoteOn {
            note: 200,
            velocity: 0.5,
        };
        assert!(client.request(too_high).is_err());
        drop(client);
        let start = Instant::now();
        while notes.lock().unwrap().len() < 4 {
            assert!(start.elapsed() < Duration::from_secs(2), "never released");
            thread::sleep(POLL);
        }
        let expected = [(60, true), (64, true), (60, false), (64, false)];
        assert_eq!(*notes.lock().unwrap(), expected);
    }

    #[test]
    fn a_restart_can_keep_its_address_and_name() {
        let listen = |port| Listen {
            port,
            token: Some("abc".into()),
            ..Listen::default()
        };
        let first = Server::start_on(info("restart"), Arc::new(Fake::default()), listen(0));
        let first = first.unwrap();
        let (port, url) = (first.instance().port, first.url());
        // As left behind by a process that was killed.
        let stale = first.instance().clone();
        drop(first);
        stale.leave_behind();
        let again = Server::start_on(info("restart"), Arc::new(Fake::default()), listen(port));
        let again = again.unwrap();
        assert_eq!(again.url(), url);
        assert_eq!(again.instance().info.id, stale.info.id);
    }

    #[test]
    fn a_change_reaches_other_clients() {
        let server = start("broadcast");
        let mut writer = Client::connect(server.instance()).unwrap();
        let mut listener = Client::connect(server.instance()).unwrap();
        listener.request(Command::Describe).unwrap();
        let (id, value) = (GAIN.to_owned(), -12.0);
        writer.request(Command::Set { id, value }).unwrap();
        let expected = ServerMessage::Changed {
            id: GAIN.into(),
            value,
        };
        assert_eq!(listener.next_message().unwrap(), expected);
    }

    #[test]
    fn a_new_patch_name_reaches_other_clients() {
        let server = start("name");
        let mut writer = Client::connect(server.instance()).unwrap();
        let mut listener = Client::connect(server.instance()).unwrap();
        listener.request(Command::Describe).unwrap();
        let name = "Bass 1".to_owned();
        writer
            .request(Command::Rename { name: name.clone() })
            .unwrap();
        assert_eq!(
            listener.next_message().unwrap(),
            ServerMessage::Patch { name }
        );
        let name = "x".repeat(MAX_NAME + 1);
        assert!(writer.request(Command::Rename { name }).is_err());
    }

    fn gain(client: &mut Client) -> f32 {
        let id = GAIN.to_owned();
        match client.request(Command::Get { id }).unwrap() {
            ServerMessage::Value { value, .. } => value,
            other => panic!("{other:?}"),
        }
    }

    fn set(client: &mut Client, value: f32) {
        let id = GAIN.to_owned();
        client.request(Command::Set { id, value }).unwrap();
    }

    #[test]
    fn a_drag_is_undone_in_one_step_and_can_be_redone() {
        let server = start("undo");
        let mut client = Client::connect(server.instance()).unwrap();
        let id = || GAIN.to_owned();
        client.request(Command::GestureBegin { id: id() }).unwrap();
        set(&mut client, -3.0);
        set(&mut client, -9.0);
        client.request(Command::GestureEnd { id: id() }).unwrap();
        client.request(Command::Undo).unwrap();
        assert_eq!(gain(&mut client), 0.0);
        client.request(Command::Redo).unwrap();
        assert_eq!(gain(&mut client), -9.0);
    }

    #[test]
    fn presets_are_saved_loaded_and_the_load_undone() {
        let folder = std::env::temp_dir().join(format!("tern-server-{}", std::process::id()));
        let listen = Listen {
            presets: Some(folder.clone()),
            ..Listen::default()
        };
        let server = Server::start_on(info("presets"), Arc::new(Fake::default()), listen);
        let server = server.unwrap();
        let mut client = Client::connect(server.instance()).unwrap();
        set(&mut client, -12.0);
        let name = || "Quiet".to_owned();
        client
            .request(Command::SavePreset {
                name: name(),
                tags: Some(vec!["Pad".into()]),
            })
            .unwrap();
        match client.request(Command::ListPresets).unwrap() {
            ServerMessage::Presets { names, tags, .. } => {
                assert!(names.iter().any(|n| n == "Quiet"));
                assert_eq!(tags["Quiet"], ["Pad"]);
            }
            other => panic!("{other:?}"),
        }
        let init = Command::LoadPreset {
            name: "Init".into(),
        };
        client.request(init).unwrap();
        // The real parameter has its own default, unlike the fake one.
        let usual = layout().params[layout().index_of(GAIN).unwrap()].default;
        assert_eq!(gain(&mut client), usual);
        client
            .request(Command::LoadPreset { name: name() })
            .unwrap();
        assert_eq!(gain(&mut client), -12.0);
        client.request(Command::Undo).unwrap();
        assert_eq!(gain(&mut client), usual);
        let missing = Command::LoadPreset {
            name: "Nothing".into(),
        };
        assert!(client.request(missing).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn typos_get_a_suggestion() {
        let server = start("typo");
        let mut client = Client::connect(server.instance()).unwrap();
        let id = "master.gian".into();
        let error = client.request(Command::Get { id }).unwrap_err();
        assert!(error.contains("did you mean \"master.gain\""), "{error}");
    }

    #[test]
    fn a_wrong_token_is_refused() {
        let server = start("token");
        let bad = InstanceFile {
            token: "wrong".into(),
            ..server.instance().clone()
        };
        assert!(Client::connect(&bad).is_err());
    }

    #[test]
    fn only_local_origins_are_allowed() {
        let local = |origin| origin_is_allowed(origin, false);
        assert!(local("http://localhost:5173"));
        assert!(local("http://tern.localhost"));
        assert!(!local("https://example.com"));
        assert!(!local("http://localhost.example.com"));
        assert!(!local("http://192.168.1.20:5173"));
    }

    #[test]
    fn the_local_network_is_let_in_only_when_asked_and_nothing_further() {
        for near in [
            "http://192.168.1.20:5173",
            "http://10.0.0.4",
            "http://172.16.3.9:80",
        ] {
            assert!(origin_is_allowed(near, true), "{near}");
        }
        for far in [
            "http://8.8.8.8",
            "http://172.32.0.1",
            "http://192.168.1.20.example.com",
            "https://192.168.1.20",
            "http://example.com",
        ] {
            assert!(!origin_is_allowed(far, true), "{far}");
        }
        assert!(is_nearby("192.168.0.2".parse().unwrap()));
        assert!(!is_nearby("1.1.1.1".parse().unwrap()));
    }

    /// Tern and Tern Dev are separate DLLs in one host process, so neither can count the other's
    /// instances. Both must still be listed, and closing one must not hide the other.
    #[test]
    fn two_servers_never_share_an_instance_file() {
        let first = start("same");
        let second = start("same");
        assert_ne!(first.instance().info.id, second.instance().info.id);
        let port = second.instance().port;
        drop(first);
        assert!(crate::list_instances().iter().any(|i| i.port == port));
    }

    #[test]
    fn dropping_the_server_stops_it_quickly() {
        let server = start("drop");
        let _client = Client::connect(server.instance()).unwrap();
        let started = Instant::now();
        drop(server);
        assert!(started.elapsed() < Duration::from_millis(500));
    }
}
