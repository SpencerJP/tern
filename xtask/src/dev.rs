//! `cargo xtask dev`: the standalone synth and the UI server, restarting the synth when Rust
//! code changes. The UI reloads itself.

use std::{
    fs,
    io::{ErrorKind, Read as _, Write as _},
    net::{IpAddr, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime},
};

use crate::{
    build::{gen_types, is_free, save_port, saved_port},
    util::{Result, cargo, install_packages, root, run},
};

/// What the standalone synth is built from. A change here restarts it.
const SOURCES: &[&str] = &[
    "Cargo.toml",
    "crates/cli",
    "crates/control",
    "crates/dsp",
    "crates/engine",
    "crates/host-dev",
    "crates/protocol",
    "crates/session",
];

/// Changes to these mean the UI's types need rewriting first.
const PROTOCOL: &[&str] = &["crates/protocol"];

pub struct Options {
    pub mute: bool,
    pub open: bool,
    pub lan: bool,
}

/// The newest change and the number of files, so deletions count too.
fn fingerprint(paths: &[&str]) -> (SystemTime, usize) {
    fn visit(path: &Path, seen: &mut (SystemTime, usize)) {
        let Ok(meta) = fs::metadata(path) else {
            return;
        };
        if meta.is_dir() {
            for entry in fs::read_dir(path).into_iter().flatten().flatten() {
                visit(&entry.path(), seen);
            }
            return;
        }
        let watched = path.extension().is_some_and(|e| e == "rs" || e == "toml");
        if watched && let Ok(modified) = meta.modified() {
            seen.0 = seen.0.max(modified);
            seen.1 += 1;
        }
    }
    let mut seen = (SystemTime::UNIX_EPOCH, 0);
    for path in paths {
        visit(&root().join(path), &mut seen);
    }
    seen
}

/// The saved port if it is free. A new one is only remembered when there was none, because
/// `Tern Dev` has the saved UI port built in.
fn port(key: &str, from: u16) -> Result<u16> {
    let saved = saved_port(key)?;
    if let Some(port) = saved
        && is_free(port)
    {
        return Ok(port);
    }
    let port = (from..from + 100)
        .find(|p| is_free(*p))
        .ok_or_else(|| format!("no free port from {from}"))?;
    if saved.is_none() || key == "engine_port" {
        save_port(key, port)?;
    }
    Ok(port)
}

fn build() -> Result {
    run(cargo(), ["build", "--package", "tern-cli"])
}

/// The synth runs from a copy, so the next build can replace the original while it plays.
fn copy_binary() -> Result<PathBuf> {
    let name = format!("tern{}", std::env::consts::EXE_SUFFIX);
    let built = root().join("target").join("debug").join(name);
    let copy = root()
        .join("target")
        .join("tern-dev")
        .join("tern-serve.exe");
    if let Some(folder) = copy.parent() {
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    // Windows may hold the file for a moment after the process has gone.
    let start = Instant::now();
    loop {
        match fs::copy(&built, &copy) {
            Ok(_) => return Ok(copy),
            Err(e) if start.elapsed() > Duration::from_secs(3) => {
                return Err(if e.kind() == ErrorKind::PermissionDenied {
                    "is `cargo xtask dev` already running in this folder?".into()
                } else {
                    format!("could not copy the synth: {e}")
                });
            }
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// A child process that is stopped when this is dropped.
struct Running(Child);

impl Running {
    fn has_exited(&mut self) -> bool {
        !matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // Closing its input asks the synth to save and leave. Vite has none, and is just killed.
        let asked = self.0.stdin.take().is_some();
        let start = Instant::now();
        while asked && start.elapsed() < Duration::from_secs(2) {
            if self.has_exited() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_synth(port: u16, mute: bool, lan: bool) -> Result<Running> {
    let mut command = Command::new(copy_binary()?);
    command
        .current_dir(root())
        .args(["serve", "--until-stdin-closes"]);
    command.args(["--port", &port.to_string()]);
    if mute {
        command.arg("--mute");
    }
    if lan {
        command.arg("--lan");
    }
    let child = command.stdin(Stdio::piped()).spawn();
    child
        .map(Running)
        .map_err(|e| format!("could not start the synth: {e}"))
}

fn wait_for(port: u16, what: &str) -> Result {
    let start = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        if start.elapsed() > Duration::from_secs(20) {
            return Err(format!("{what} did not start"));
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Is this checkout's Vite already serving on `port`, started by `cargo xtask ui`?
fn is_our_vite(port: u16) -> bool {
    let ask = || -> std::io::Result<String> {
        let mut stream = TcpStream::connect(("127.0.0.1", port))?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.write_all(b"GET /__tern_folder HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n")?;
        let mut reply = String::new();
        stream.read_to_string(&mut reply)?;
        Ok(reply)
    };
    let plain = |p: &str| p.trim().replace('\\', "/").to_lowercase();
    let ours = plain(&root().join("ui").display().to_string());
    ask().is_ok_and(|reply| {
        reply
            .split_once("\r\n\r\n")
            .is_some_and(|(_, folder)| plain(folder) == ours)
    })
}

/// Vite's port, and the server if we had to start one. Run without pnpm in between, so that
/// stopping it leaves nothing behind.
fn vite(lan: bool) -> Result<(u16, Option<Running>)> {
    if let Some(port) = saved_port("vite_port")?
        && is_our_vite(port)
    {
        println!("using the UI server already on port {port}");
        if lan {
            println!("if a phone cannot load the page, stop that server and run this again");
        }
        return Ok((port, None));
    }
    let port = port("vite_port", 5173)?;
    let mut command = Command::new("node");
    command
        .current_dir(root().join("ui"))
        .args(["node_modules/vite/bin/vite.js"])
        .env("TERN_VITE_PORT", port.to_string());
    if lan {
        command.env("TERN_LAN", "1");
    }
    let child = command.spawn();
    let server = child.map_err(|e| format!("could not start Vite: {e}"))?;
    Ok((port, Some(Running(server))))
}

/// This computer's address on the local network: the one it would use to reach outwards.
/// Connecting a UDP socket only picks a route, and sends nothing.
pub(crate) fn lan_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect(("192.0.2.1", 9)).ok()?;
    let address = socket.local_addr().ok()?.ip();
    match address {
        IpAddr::V4(a) if a.is_private() => Some(address),
        _ => None,
    }
}

fn open_browser(url: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // Quoted by hand, or `cmd` splits the address at `=`.
        let line = format!("/c start \"\" \"{url}\"");
        let _ = Command::new("cmd").raw_arg(line).status();
    }
    #[cfg(not(windows))]
    let _ = Command::new("xdg-open").arg(url).status();
}

pub fn dev(options: Options) -> Result {
    if !root().join("ui").join("node_modules").exists() {
        install_packages(&root().join("ui"))?;
    }
    let engine_port = port("engine_port", 7400)?;

    let mut built = fingerprint(SOURCES);
    let mut protocol = fingerprint(PROTOCOL);
    build()?;
    let mut synth = Some(start_synth(engine_port, options.mute, options.lan)?);
    wait_for(engine_port, "the synth")?;

    let (vite_port, mut server) = vite(options.lan)?;
    wait_for(vite_port, "Vite")?;

    let token = fs::read_to_string(root().join(".tern-dev").join("token"))
        .map_err(|e| format!("no token: {e}"))?;
    let link = |host: &str| {
        let token = token.trim();
        format!("http://{host}:{vite_port}/#ws=ws://{host}:{engine_port}/?token={token}")
    };
    let url = link("127.0.0.1");
    println!("\nTern is at {url}\nSaving a .rs file restarts it. Ctrl+C stops.\n");
    if options.lan {
        match lan_address() {
            Some(address) => {
                let link = link(&address.to_string());
                match crate::qr::draw(&link) {
                    Ok(code) => println!("Scan with a phone or tablet on this network:\n\n{code}"),
                    Err(e) => eprintln!("{e}"),
                }
                println!(
                    "Or open:\n{link}\n\nAnyone on the network with that link can play and change \
                     the synth. The sound comes out of this computer.\n"
                );
            }
            None => println!("no local network address found"),
        }
    }
    if options.open {
        open_browser(&url);
    }

    loop {
        thread::sleep(Duration::from_millis(500));
        if server.as_mut().is_some_and(Running::has_exited) {
            return Err("Vite stopped".into());
        }
        if synth.as_mut().is_some_and(Running::has_exited) {
            eprintln!("the synth stopped; save a .rs file to try again");
            synth = None;
        }
        let now = fingerprint(SOURCES);
        if now == built {
            continue;
        }
        built = now;
        let types = fingerprint(PROTOCOL);
        if types != protocol {
            protocol = types;
            if let Err(e) = gen_types() {
                eprintln!("{e}");
            }
        }
        if build().is_err() {
            eprintln!("build failed; the old synth keeps playing");
            continue;
        }
        // The old one has to be gone before its file can be replaced.
        drop(synth.take());
        match start_synth(engine_port, options.mute, options.lan) {
            Ok(new) => synth = Some(new),
            Err(e) => eprintln!("{e}"),
        }
    }
}
