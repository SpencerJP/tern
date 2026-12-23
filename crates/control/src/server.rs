use std::{
    io,
    net::{IpAddr, TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use tern_protocol::{InstanceInfo, ServerMessage};
use tern_session::{Connection, Session, Target, presets::Store};
use tungstenite::{
    Message, WebSocket,
    handshake::server::{ErrorResponse, Request as HttpRequest, Response},
    http::StatusCode,
};

use crate::{InstanceFile, presets};

/// How often each connection checks for value changes. Also bounds how long shutdown takes.
const POLL: Duration = Duration::from_millis(16);

const ACCEPT_THREAD: &str = "tern-control";
const CLIENT_THREAD: &str = "tern-client";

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
            stop: stop.clone(),
            lan: listen.lan,
            session: Session::new(file.info.clone(), target, store(listen.presets)),
            started: Instant::now(),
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
    stop: Arc<AtomicBool>,
    lan: bool,
    session: Session,
    /// What the session's times count from.
    started: Instant,
}

/// Presets as files, in the given folder or the usual one.
fn store(folder: Option<PathBuf>) -> Option<Box<dyn Store>> {
    let folder = folder.or_else(presets::default_folder)?;
    Some(Box::new(presets::Folder(folder)))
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

    let mut client = shared.session.connect();
    run_client(&mut socket, shared, &mut client);
    shared.session.disconnect(client);
    let _ = socket.close(None);
    let _ = socket.flush();
}

fn run_client(socket: &mut WebSocket<TcpStream>, shared: &Shared, client: &mut Connection) {
    while !shared.stop.load(Ordering::Relaxed) {
        match socket.read() {
            Ok(Message::Text(text)) => {
                let now = shared.started.elapsed();
                let reply = shared.session.receive(client, &text, now);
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
        for message in shared.session.changes(client) {
            if send(socket, &message).is_err() {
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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tern_engine::layout;
    use tern_protocol::{Command, ParamInfo};
    use tern_session::MAX_NAME;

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
