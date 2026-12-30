//! `cargo xtask web`: builds the synth that runs wholly in a browser, as a folder for a web host,
//! and serves it to this computer.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    speed,
    util::{Result, cargo, pnpm, root, run},
};

const PORT: u16 = 5181;

/// Writes `target/web`: the UI, the engine and the audio worklet.
pub fn pack() -> Result {
    speed::build()?;
    let out = root().join("target/web");
    // Relative addresses, so the folder works wherever a host puts it.
    let build = ["exec", "vite", "build", "--mode", "web", "--base", "./"];
    let to = ["--outDir", "../target/web", "--emptyOutDir"];
    run(pnpm(), build.into_iter().chain(to))?;
    for (from, to) in [
        ("web/app/worklet.js", "worklet.js"),
        (
            "target/wasm32-unknown-unknown/release/tern_web.wasm",
            "tern.wasm",
        ),
    ] {
        std::fs::copy(root().join(from), out.join(to)).map_err(|e| format!("{from}: {e}"))?;
    }
    notices("tern-web", &out)?;
    println!("{}", out.display());
    Ok(())
}

/// Writes `licences.txt`: the notices of everything built into the page, which their licences ask
/// to travel with it. `package` is the crate that holds the rest.
pub(crate) fn notices(package: &str, out: &std::path::Path) -> Result {
    let mut command = cargo();
    command.args(["tree", "-p", package, "--target", "wasm32-unknown-unknown"]);
    command.args(["-e", "normal", "--prefix", "none", "--format", "{p}"]);
    let tree = read_output(command)?;
    let mut command = cargo();
    command.args(["metadata", "--format-version", "1"]);
    let metadata: serde_json::Value =
        serde_json::from_str(&read_output(command)?).map_err(|e| format!("metadata: {e}"))?;

    // Each line of the tree starts "name vX.Y.Z".
    let used: BTreeSet<(&str, &str)> = tree
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?, words.next()?.strip_prefix('v')?))
        })
        .collect();
    let mut folders = BTreeMap::new();
    let mut declared = BTreeMap::new();
    for package in metadata["packages"].as_array().into_iter().flatten() {
        let text = |key: &str| package[key].as_str().unwrap_or_default();
        // Ours have no source; the licence at the top of the page's repository covers them.
        if !package["source"].is_null() && used.contains(&(text("name"), text("version"))) {
            let manifest = std::path::Path::new(text("manifest_path"));
            if let Some(folder) = manifest.parent() {
                if let Some(licence) = package["license"].as_str() {
                    let named = format!("{} {}", text("name"), text("version"));
                    let from = text("repository");
                    declared.insert(named, format!("\nLicence: {licence}\n{from}\n"));
                }
                folders.insert(
                    format!("{} {}", text("name"), text("version")),
                    folder.to_owned(),
                );
            }
        }
    }
    folders.insert("IBM Plex Sans".to_owned(), root().join("ui/src/fonts"));
    for name in ["react", "react-dom", "scheduler"] {
        let ui = root().join("ui/node_modules");
        // pnpm links only direct dependencies here; the others sit beside them in its store.
        let direct = ui.join(name);
        let folder = if direct.is_dir() {
            direct
        } else {
            let react = std::fs::canonicalize(ui.join("react-dom"));
            react
                .map_err(|e| format!("react-dom: {e}"))?
                .join("..")
                .join(name)
        };
        folders.insert(name.to_owned(), folder);
    }

    let mut all = String::from("This page includes the following software.\n");
    for (name, folder) in folders {
        let mut files: Vec<_> = std::fs::read_dir(&folder)
            .map_err(|e| format!("{name}: {e}"))?
            .filter_map(std::result::Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                let file = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                let file = file.to_ascii_uppercase();
                path.is_file()
                    && ["LICENSE", "LICENCE", "COPYING"]
                        .iter()
                        .any(|s| file.starts_with(s))
            })
            .collect();
        files.sort();
        all.push_str(&format!("\n\n==== {name} ====\n"));
        if files.is_empty() {
            // Some crates ship none; what they declare has to do.
            let declared = declared
                .get(&name)
                .ok_or_else(|| format!("no licence for {name}"))?;
            all.push_str(declared);
        }
        for file in files {
            let text = std::fs::read_to_string(&file).map_err(|e| format!("{name}: {e}"))?;
            all.push('\n');
            all.push_str(&text);
        }
    }
    let ours =
        std::fs::read_to_string(root().join("LICENSE")).map_err(|e| format!("LICENSE: {e}"))?;
    all = format!("Tern\n\n{ours}\n\n{all}");
    std::fs::write(out.join("licences.txt"), all).map_err(|e| format!("licences.txt: {e}"))
}

fn read_output(mut command: std::process::Command) -> Result<String> {
    let output = command.output().map_err(|e| format!("cargo: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    String::from_utf8(output.stdout).map_err(|e| format!("cargo: {e}"))
}

/// Serves the folder to this computer. A phone needs it on an https host, because browsers give
/// audio worklets to no other address but this computer's own.
pub fn serve() -> Result {
    pack()?;
    speed::serve(speed::folder(&root().join("target/web"))?, PORT, false)
}
