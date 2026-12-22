use std::{
    collections::HashSet,
    io,
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use tern_protocol::{Command, InstanceInfo, ParamInfo, Request, ServerMessage};
use tungstenite::{
    Message, WebSocket,
    handshake::server::{ErrorResponse, Request as HttpRequest, Response},
    http::StatusCode,
};

use crate::InstanceFile;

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
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let mut file = InstanceFile {
            port: listener.local_addr()?.port(),
            pid: std::process::id(),
            token: random_token()?,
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

fn random_token() -> io::Result<String> {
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

    let mut gestures = HashSet::new();
    run_client(&mut socket, shared, &mut gestures);
    // A client that vanished mid-drag must not leave the host waiting for the end of the edit.
    for id in gestures {
        let _ = shared.target.gesture(&id, false);
    }
    let _ = socket.close(None);
    let _ = socket.flush();
}

fn run_client(socket: &mut WebSocket<TcpStream>, shared: &Shared, gestures: &mut HashSet<String>) {
    let mut known = shared.target.params();
    let mut known_name = shared.target.patch_name();
    while !shared.stop.load(Ordering::Relaxed) {
        match socket.read() {
            Ok(Message::Text(text)) => {
                let reply = match serde_json::from_str::<Request>(&text) {
                    Ok(request) => {
                        match &request.command {
                            Command::GestureBegin { id } => gestures.insert(id.clone()),
                            Command::GestureEnd { id } => gestures.remove(id),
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

fn handle(shared: &Shared, request: Request) -> ServerMessage {
    let seq = request.seq;
    let target = &shared.target;
    let result = match request.command {
        Command::Describe => Ok(ServerMessage::Described {
            seq,
            instance: shared.info.clone(),
            params: target.params(),
            patch: target.patch_name(),
        }),
        Command::Rename { name } if name.chars().count() > MAX_NAME => {
            Err(format!("a patch name has at most {MAX_NAME} characters"))
        }
        Command::Rename { name } => {
            target.rename(&name);
            Ok(ServerMessage::Ok { seq, note: None })
        }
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

    struct Fake(Mutex<f32>, Mutex<String>);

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
        fn patch_name(&self) -> String {
            self.1.lock().unwrap().clone()
        }
        fn rename(&self, name: &str) {
            *self.1.lock().unwrap() = name.into();
        }
    }

    fn start(name: &str) -> Server {
        let info = InstanceInfo {
            id: format!("test-{name}-{}", std::process::id()),
            product: "Test".into(),
            version: "0".into(),
            branch: String::new(),
            commit: String::new(),
            worktree: String::new(),
        };
        Server::start(info, Arc::new(Fake(Mutex::new(0.0), Mutex::default()))).unwrap()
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
