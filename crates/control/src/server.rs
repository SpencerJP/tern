use std::{
    collections::{BTreeSet, HashSet},
    io,
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use tern_engine::{FxOrder, Route, UserTable, modulation, patch::table_slot};
use tern_protocol::{Command, InstanceInfo, LfoInfo, ParamInfo, Request, RouteInfo, ServerMessage};
use tungstenite::{
    Message, WebSocket,
    handshake::server::{ErrorResponse, Request as HttpRequest, Response},
    http::StatusCode,
};

use crate::{Extras, InstanceFile};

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
        let listener = TcpListener::bind(("127.0.0.1", listen.port))?;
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
    request: &HttpRequest,
    response: Response,
) -> Result<Response, ErrorResponse> {
    let token_ok = request.uri().query() == Some(&format!("token={token}"));
    let origin_ok = match request.headers().get("origin") {
        None => true,
        Some(value) => value.to_str().is_ok_and(origin_is_local),
    };
    if token_ok && origin_ok {
        return Ok(response);
    }
    let mut refusal = ErrorResponse::new(Some("wrong token or origin".into()));
    *refusal.status_mut() = StatusCode::FORBIDDEN;
    Err(refusal)
}

fn origin_is_local(origin: &str) -> bool {
    let Some(host) = origin.strip_prefix("http://") else {
        return false;
    };
    let host = host.split(':').next().unwrap_or("");
    matches!(host, "localhost" | "127.0.0.1" | "tern.localhost")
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
    let check = |request: &HttpRequest, response| authorise(&shared.token, request, response);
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
    notes: BTreeSet<u8>,
}

fn run_client(socket: &mut WebSocket<TcpStream>, shared: &Shared, held: &mut Held) {
    let mut known = shared.target.params();
    let mut known_name = shared.target.patch_name();
    let version = || shared.target.extras().map_or(0, Extras::version);
    let mut known_version = version();
    while !shared.stop.load(Ordering::Relaxed) {
        match socket.read() {
            Ok(Message::Text(text)) => {
                let reply = match serde_json::from_str::<Request>(&text) {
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
                        handle(shared, request)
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

fn handle(shared: &Shared, request: Request) -> ServerMessage {
    let seq = request.seq;
    let target = &shared.target;
    let result = match request.command {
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
        assert!(origin_is_local("http://localhost:5173"));
        assert!(origin_is_local("http://tern.localhost"));
        assert!(!origin_is_local("https://example.com"));
        assert!(!origin_is_local("http://localhost.example.com"));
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
