//! `cargo xtask speed`: builds the engine for the browser and serves a page that times it.

use std::{
    collections::HashMap,
    io::{BufRead as _, BufReader, Write as _},
    net::{IpAddr, TcpListener, TcpStream},
    time::Duration,
};

use crate::util::{Result, cargo, root};

const PORT: u16 = 5180;

pub(crate) struct File {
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

/// A folder's files by their addresses, for serving it as a web host would.
pub(crate) fn folder(from: &std::path::Path) -> Result<HashMap<String, File>> {
    fn visit(dir: &std::path::Path, at: &str, into: &mut HashMap<String, File>) -> Result {
        let fail = |e: std::io::Error| format!("{}: {e}", dir.display());
        for entry in std::fs::read_dir(dir).map_err(fail)? {
            let path = entry.map_err(fail)?.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let address = format!("{at}/{}", escape(name));
            if path.is_dir() {
                visit(&path, &address, into)?;
                continue;
            }
            let kind = match path.extension().and_then(|e| e.to_str()) {
                Some("html") => "text/html; charset=utf-8",
                Some("js") => "text/javascript",
                Some("css") => "text/css",
                Some("wasm") => "application/wasm",
                Some("json") => "application/json",
                Some("txt") => "text/plain; charset=utf-8",
                _ => "application/octet-stream",
            };
            let bytes = std::fs::read(&path).map_err(fail)?;
            // A folder's address gives its page.
            let address = match address.strip_suffix("/index.html") {
                Some(folder) => format!("{folder}/"),
                None => address,
            };
            into.insert(address, File { kind, bytes });
        }
        Ok(())
    }
    let mut files = HashMap::new();
    visit(from, "", &mut files)?;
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

/// Panic messages carry source paths, which would put the builder's user name on a web page.
fn hide_folders() -> String {
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME"));
    // The last match wins, so the repository comes after the home folder that may hold it.
    let flags: Vec<String> = [
        (home.ok(), "~"),
        (root().to_str().map(str::to_owned), "tern"),
    ]
    .into_iter()
    .filter_map(|(from, to)| Some(format!("'--remap-path-prefix={}={to}'", from?)))
    .collect();
    format!(
        "target.wasm32-unknown-unknown.rustflags=[{}]",
        flags.join(",")
    )
}

pub(crate) fn build() -> Result {
    build_wasm(&["build", "-p", "tern-web"])
}

/// Runs cargo for the browser's kind of machine, with a release build.
pub(crate) fn build_wasm(args: &[&str]) -> Result {
    let status = cargo()
        .args(args)
        .arg("--release")
        .args(["--target", "wasm32-unknown-unknown"])
        .args(["--config", &hide_folders()])
        .status()
        .map_err(|e| format!("cargo: {e}"))?;
    if !status.success() {
        return Err("the browser build failed. Is the target installed? Run \
                    `rustup target add wasm32-unknown-unknown`"
            .into());
    }
    Ok(())
}

/// Writes the page as a folder, for putting on a web host.
pub fn pack() -> Result {
    build()?;
    let out = root().join("target/speed-page");
    let fail = |e: std::io::Error| format!("{}: {e}", out.display());
    std::fs::create_dir_all(out.join("presets")).map_err(fail)?;
    for (path, file) in files()? {
        let name = match path.as_str() {
            "/" => "index.html".into(),
            // The server's addresses are escaped, and files are not.
            path => path
                .trim_start_matches('/')
                .replace("%20", " ")
                .replace("%23", "#")
                .replace("%25", "%"),
        };
        std::fs::write(out.join(name), file.bytes).map_err(fail)?;
    }
    println!("{}", out.display());
    Ok(())
}

pub fn speed(lan: bool) -> Result {
    build()?;
    serve(files()?, PORT, lan)
}

pub(crate) fn serve(files: HashMap<String, File>, port: u16, lan: bool) -> Result {
    let files = std::sync::Arc::new(files);
    let bind = if lan { "0.0.0.0" } else { "127.0.0.1" };
    let listener =
        TcpListener::bind((bind, port)).map_err(|e| format!("cannot listen on {port}: {e}"))?;
    if lan {
        match crate::dev::lan_address() {
            Some(address) => {
                let link = format!("http://{address}:{port}/");
                match crate::qr::draw(&link) {
                    Ok(code) => println!("Scan with a phone on this network:\n\n{code}"),
                    Err(e) => eprintln!("{e}"),
                }
                println!("Or open {link}");
            }
            None => eprintln!("no local network address found"),
        }
    }
    println!("On this computer: http://127.0.0.1:{port}/\nCtrl+C stops.");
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
