//! Keeps Tern free of the studio, which is built on top of it (PLAN-STUDIO.md, 2.2).

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{
    speed,
    util::{Result, cargo, pnpm, root, run},
    web,
};

/// Everything that is the studio's alone, except its lines in this tool.
const FOLDERS: [&str; 3] = ["crates/song", "crates/studio", "ui/src/studio"];
const CRATES: [&str; 2] = ["tern-song", "tern-studio"];
const PORT: u16 = 5182;
/// Folders that builds make.
const MADE: [&str; 3] = ["target", "node_modules", "dist"];

/// Writes the page's types from the song crate's.
pub fn gen_types() -> Result {
    if !root().join("crates/song").exists() {
        return Ok(());
    }
    let mut command = cargo();
    command.env("TERN_WRITE_TYPES", "1");
    let args = ["test", "--quiet", "--package", "tern-song"];
    run(command, args.into_iter().chain(["generated_types"]))
}

/// Writes `target/web`, the synth's page as ever, and `target/web/studio` beside it.
pub fn pack() -> Result {
    web::pack()?;
    // Only here are these made into libraries for a page; elsewhere they are plain crates.
    for args in [
        &["rustc", "-p", "tern-song", "--features", "page"][..],
        &["rustc", "-p", "tern-studio"],
    ] {
        let library = ["--lib", "--crate-type", "cdylib"];
        speed::build_wasm(&[args, &library].concat())?;
    }
    let build = ["exec", "vite", "build", "src/studio", "--mode", "web"];
    // Addresses are from the page's own folder.
    let to = ["--base", "./", "--config", "vite.config.ts"];
    let into = ["--outDir", "../../../target/web/studio", "--emptyOutDir"];
    run(pnpm(), build.into_iter().chain(to).chain(into))?;
    let out = root().join("target/web/studio");
    let wasm = "target/wasm32-unknown-unknown/release";
    for (from, to) in [
        ("ui/src/studio/worklet.js".into(), "worklet.js"),
        ("ui/src/studio/builder.js".into(), "builder.js"),
        ("ui/src/studio/bouncer.js".into(), "bouncer.js"),
        ("ui/src/studio/seeker.js".into(), "seeker.js"),
        (format!("{wasm}/tern_song.wasm"), "song.wasm"),
        (format!("{wasm}/tern_studio.wasm"), "studio.wasm"),
    ] {
        fs::copy(root().join(&from), out.join(to)).map_err(|e| format!("{from}: {e}"))?;
    }
    let guide = ["src/studio/writeGuide.ts", "../target/web/llms.txt"];
    run(node(), guide)?;
    // Points from the synth's page to the studio, in the packed copy alone.
    let page = root().join("target/web/index.html");
    let fail = |e| format!("the synth's page: {e}");
    let html = fs::read_to_string(&page).map_err(fail)?;
    let beside = fs::read_to_string(root().join("ui/src/studio/beside.html")).map_err(fail)?;
    let (body, end) = html
        .rsplit_once("  </body>")
        .ok_or("the synth's page has no end")?;
    fs::write(&page, format!("{body}{beside}  </body>{end}")).map_err(fail)?;
    web::notices("tern-studio", &out)
}

/// Node, which reads TypeScript by itself.
fn node() -> Command {
    let mut command = Command::new("node");
    command.current_dir(root().join("ui"));
    command
}

/// Runs the examples in the studio's guide for scripts, in a browser.
pub fn try_guide() -> Result {
    pack()?;
    run(node(), ["src/studio/tryGuide.ts", "../target/web"])
}

pub fn serve() -> Result {
    pack()?;
    let folder = root().join("target/web");
    println!("The studio is at http://127.0.0.1:{PORT}/studio/, and the synth at /");
    speed::serve(speed::folder(&folder)?, PORT, false)
}

fn output(mut command: Command) -> Result<Vec<u8>> {
    let output = command.output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

/// The quick checks. `alone` is the proof.
pub fn check() -> Result {
    let mut command = cargo();
    command.args(["metadata", "--format-version", "1", "--no-deps"]);
    let metadata: serde_json::Value =
        serde_json::from_slice(&output(command)?).map_err(|e| format!("metadata: {e}"))?;
    for package in metadata["packages"].as_array().into_iter().flatten() {
        let name = package["name"].as_str().unwrap_or_default();
        // Tests and build scripts count too: Tern must build with the studio deleted.
        for dependency in package["dependencies"].as_array().into_iter().flatten() {
            let needs = dependency["name"].as_str().unwrap_or_default();
            if CRATES.contains(&needs) && name != "tern-studio" {
                return Err(format!(
                    "{name} must not depend on {needs} (see PLAN-STUDIO.md, 2.2)"
                ));
            }
            if name == "tern-song" && needs.starts_with("tern-") {
                return Err(format!("tern-song must not depend on {needs}"));
            }
        }
    }

    let ui = root().join("ui");
    let mut files = vec![ui.join("index.html")];
    list(&ui.join("src"), &mut files)?;
    for file in files {
        if file.starts_with(ui.join("src/studio")) {
            continue;
        }
        let text = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        if String::from_utf8_lossy(&text).contains("/studio") {
            return Err(format!(
                "{} must not use the studio (see PLAN-STUDIO.md, 2.2)",
                file.display()
            ));
        }
    }
    let tests = ["--test", "--test-reporter=dot", "src/studio/*.test.ts"];
    run(node(), tests)
}

/// Adds every file under a folder, leaving out what builds make.
fn list(folder: &Path, files: &mut Vec<PathBuf>) -> Result {
    let fail = |e| format!("{}: {e}", folder.display());
    for entry in fs::read_dir(folder).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        if !entry.file_type().map_err(fail)?.is_dir() {
            files.push(entry.path());
        } else if !MADE.iter().any(|name| entry.file_name() == *name) {
            list(&entry.path(), files)?;
        }
    }
    Ok(())
}

/// Copies the repository without the studio, then builds and tests all of Tern from the copy.
pub fn alone() -> Result {
    let copy = root().join("target/alone");
    let mut git = Command::new("git");
    git.current_dir(root());
    git.args(["ls-files", "-z", "--cached", "--others"]);
    git.arg("--exclude-standard");
    let listed = String::from_utf8_lossy(&output(git)?).into_owned();
    let wanted: BTreeSet<&str> = listed
        .split('\0')
        .filter(|f| !f.is_empty() && root().join(f).is_file())
        .filter(|f| {
            !FOLDERS
                .iter()
                .any(|folder| Path::new(f).starts_with(folder))
        })
        .collect();

    fs::create_dir_all(&copy).map_err(|e| format!("{}: {e}", copy.display()))?;
    let mut there = Vec::new();
    list(&copy, &mut there)?;
    for file in there {
        let name = file.strip_prefix(&copy).unwrap_or(&file).to_string_lossy();
        if !wanted.contains(name.replace('\\', "/").as_str()) {
            fs::remove_file(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        }
    }
    // Cargo reads any folder in `crates` as one of the workspace's, even an empty one.
    for folder in FOLDERS.map(|f| copy.join(f)).iter().filter(|f| f.exists()) {
        fs::remove_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    for name in wanted {
        let (from, to) = (root().join(name), copy.join(name));
        let bytes = fs::read(&from).map_err(|e| format!("{name}: {e}"))?;
        // An unchanged file keeps its time, so only changes are built again.
        if fs::read(&to).is_ok_and(|old| old == bytes) {
            continue;
        }
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder).map_err(|e| format!("{name}: {e}"))?;
        }
        fs::write(&to, bytes).map_err(|e| format!("{name}: {e}"))?;
    }

    // The copy's own tool, so its paths are the copy's.
    for args in [&["setup"][..], &["test"], &["web", "--pack"]] {
        let mut command = cargo();
        command.current_dir(&copy).env_remove("CARGO_TARGET_DIR");
        let tool = ["run", "--quiet", "--package", "xtask", "--"];
        run(command, tool.iter().chain(args))?;
    }
    println!("Tern builds and passes its tests without the studio");
    Ok(())
}
