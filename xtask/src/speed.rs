//! `cargo xtask speed`: builds the engine for the browser and serves a page that times it.

use std::{
    collections::HashMap,
    io::{BufRead as _, BufReader, Write as _},
    net::{IpAddr, TcpListener, TcpStream},
    time::Duration,
};

use crate::util::{Result, cargo, root};

const PORT: u16 = 5180;

struct File {
    kind: &'static str,
    bytes: Vec<u8>,
}

/// Everything the page may ask for, read once. Nothing else is served.
fn files() -> Result<HashMap<String, File>> {
    let root = root();
    let read = |path: &std::path::Path| {
        std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
    };
    let mut files = HashMap::new();
    let mut add = |name: String, kind, bytes| files.insert(name, File { kind, bytes });
    let page = root.join("web/speed");
    add(
        "/".into(),
        "text/html; charset=utf-8",
        read(&page.join("index.html"))?,
    );
    for name in ["main.js", "bench.js", "synth.js", "worklet.js"] {
        add(
            format!("/{name}"),
            "text/javascript",
            read(&page.join(name))?,
        );
    }
    let wasm = root.join("target/wasm32-unknown-unknown/release/tern_web.wasm");
    add("/tern.wasm".into(), "application/wasm", read(&wasm)?);
    let mut names = Vec::new();
    let presets = root.join("presets/factory");
    for entry in std::fs::read_dir(&presets).map_err(|e| format!("presets: {e}"))? {
        let path = entry.map_err(|e| format!("presets: {e}"))?.path();
        let Some(name) = path.file_stem().and_then(|n| n.to_str()) else {
            continue;
        };
        add(
            format!("/presets/{}.json", escape(name)),
            "application/json",
            read(&path)?,
        );
        names.push(name.to_owned());
    }
    names.sort();
    let list = serde_json::to_vec(&names).map_err(|e| e.to_string())?;
    add("/presets.json".into(), "application/json", list);
    Ok(files)
}

/// As the browser's `encodeURIComponent`, for the characters preset names use.
fn escape(name: &str) -> String {
    name.replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23")
}

fn answer(mut stream: TcpStream, files: &HashMap<String, File>) -> std::io::Result<()> {
    // A browser may open a connection and send nothing.
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut lines = BufReader::new(&stream).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    // The rest of the headers, so closing does not reset the connection.
    for line in lines {
        if line?.is_empty() {
            break;
        }
    }
    let path = request.split(' ').nth(1).unwrap_or_default();
    let (status, kind, bytes) = match files.get(path) {
        Some(file) => ("200 OK", file.kind, &file.bytes[..]),
        None => ("404 Not Found", "text/plain", &b"not found"[..]),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n",
        bytes.len()
    )?;
    stream.write_all(bytes)
}

pub fn speed(lan: bool) -> Result {
    let status = cargo()
        .args(["build", "--release", "-p", "tern-web"])
        .args(["--target", "wasm32-unknown-unknown"])
        .status()
        .map_err(|e| format!("cargo: {e}"))?;
    if !status.success() {
        return Err("the browser build failed. Is the target installed? Run \
                    `rustup target add wasm32-unknown-unknown`"
            .into());
    }
    let files = std::sync::Arc::new(files()?);
    let bind = if lan { "0.0.0.0" } else { "127.0.0.1" };
    let listener =
        TcpListener::bind((bind, PORT)).map_err(|e| format!("cannot listen on {PORT}: {e}"))?;
    if lan {
        match crate::dev::lan_address() {
            Some(address) => {
                let link = format!("http://{address}:{PORT}/");
                match crate::qr::draw(&link) {
                    Ok(code) => println!("Scan with a phone on this network:\n\n{code}"),
                    Err(e) => eprintln!("{e}"),
                }
                println!("Or open {link}");
            }
            None => eprintln!("no local network address found"),
        }
    }
    println!("On this computer: http://127.0.0.1:{PORT}/\nCtrl+C stops.");
    for stream in listener.incoming().filter_map(std::io::Result::ok) {
        let nearby = stream.peer_addr().is_ok_and(|peer| match peer.ip() {
            IpAddr::V4(a) => a.is_loopback() || a.is_private() || a.is_link_local(),
            IpAddr::V6(a) => a.is_loopback(),
        });
        if nearby {
            let files = files.clone();
            // A dropped connection is the browser's business.
            std::thread::spawn(move || drop(answer(stream, &files)));
        }
    }
    Ok(())
}
