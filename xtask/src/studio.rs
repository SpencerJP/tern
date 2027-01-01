//! Keeps Tern free of the studio, which is built on top of it (PLAN-STUDIO.md, 2.2).

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{
    speed,
    util::{Result, cargo, install_packages, pnpm, root, run},
    web,
};

/// Everything that is the studio's alone, except its lines in this tool.
const FOLDERS: [&str; 3] = ["crates/song", "crates/studio", "ui/src/studio"];
const CRATES: [&str; 2] = ["tern-song", "tern-studio"];
const PORT: u16 = 5182;
/// What can be left out of the page, one folder each (PLAN-FEATURES.md, 2.4).
const FEATURES: &str = "ui/src/studio/features";
/// Folders that builds make.
const MADE: [&str; 3] = ["target", "node_modules", "dist"];

/// Writes the page's types from the song crate's.
pub fn gen_types() -> Result {
    if !root().join("crates/song").exists() {
        return Ok(());
    }
    let mut command = cargo();
    command.env("TERN_WRITE_TYPES", "1");
    let packages = ["--package", "tern-song", "--package", "tern-studio"];
    let args = ["test", "--quiet"].into_iter().chain(packages);
    run(command, args.chain(["generated_types"]))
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
    page(&root())?;
    let out = root().join("target/web/studio");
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

/// Builds the studio's page in a checkout or a copy of one, into its `target/web`, with this one's
/// WebAssembly.
fn page(of: &Path) -> Result {
    let ui = of.join("ui");
    let mut vite = pnpm();
    vite.current_dir(&ui);
    let build = ["exec", "vite", "build", "src/studio", "--mode", "web"];
    // Addresses are from the page's own folder.
    let to = ["--base", "./", "--config", "vite.config.ts"];
    let into = ["--outDir", "../../../target/web/studio", "--emptyOutDir"];
    run(vite, build.into_iter().chain(to).chain(into))?;

    let mut copied = Vec::new();
    // Threads of their own load these as they are.
    let own = ["worklet.js", "builder.js", "bouncer.js"];
    copied.extend(own.map(|name| ui.join("src/studio").join(name)));
    list(&of.join(FEATURES), &mut copied)?;
    copied.retain(|f| f.extension().is_some_and(|e| e == "js"));
    let wasm = root().join("target/wasm32-unknown-unknown/release");
    let named = |f: PathBuf| (f.file_name().map(PathBuf::from).unwrap_or_default(), f);
    let mut copied: Vec<_> = copied.into_iter().map(named).collect();
    copied.push(("song.wasm".into(), wasm.join("tern_song.wasm")));
    copied.push(("studio.wasm".into(), wasm.join("tern_studio.wasm")));
    let out = of.join("target/web/studio");
    for (name, from) in copied {
        fs::copy(&from, out.join(name)).map_err(|e| format!("{}: {e}", from.display()))?;
    }
    let guide = ["src/studio/writeGuide.ts", "../target/web/llms.txt"];
    run(node(&ui), guide)
}

/// Node, which reads TypeScript by itself.
fn node(ui: &Path) -> Command {
    let mut command = Command::new("node");
    command.current_dir(ui);
    command
}

/// Builds the page with one feature's folder and lines taken out, in a copy, to prove that nothing
/// else needs it.
pub fn without(feature: &str) -> Result {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let folder = Path::new(FEATURES).join(feature);
    if feature.is_empty() || !feature.chars().all(plain) || !root().join(&folder).is_dir() {
        return Err(format!("there is no feature \"{feature}\" in {FEATURES}"));
    }
    let to = root().join("target/without");
    copy(&to, &[&format!("{FEATURES}/{feature}")])?;
    let list = to.join(FEATURES).join("index.ts");
    let fail = |e| format!("{}: {e}", list.display());
    let text = fs::read_to_string(&list).map_err(fail)?;
    let from = format!("\"./{feature}/feature\"");
    let its = |line: &&str| line.contains(&from) || line.trim() == format!("{feature},");
    if text.lines().filter(its).count() != 2 {
        return Err(format!(
            "{feature} must have two lines in {FEATURES}/index.ts"
        ));
    }
    let rest: Vec<&str> = text.lines().filter(|line| !its(line)).collect();
    fs::write(&list, rest.join("\n") + "\n").map_err(fail)?;

    let ui = to.join("ui");
    install_packages(&ui)?;
    let mut types = pnpm();
    types.current_dir(&ui);
    run(types, ["exec", "tsc", "--noEmit"])?;
    unit_tests(&ui)?;
    page(&to)?;
    println!(
        "The studio's page builds without {feature}: {}",
        to.join("target/web/studio").display()
    );
    Ok(())
}

fn unit_tests(ui: &Path) -> Result {
    let tests = ["src/studio/*.test.ts", "src/studio/features/**/*.test.ts"];
    let how = ["--test", "--test-reporter=dot"];
    run(node(ui), how.into_iter().chain(tests))
}

/// Runs the examples in the studio's guide for scripts, in a browser.
pub fn try_guide() -> Result {
    pack()?;
    let guide = ["src/studio/tryGuide.ts", "../target/web"];
    run(node(&root().join("ui")), guide)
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
    features_apart(&ui)?;
    unit_tests(&ui)
}

/// The studio's own code must not know its features, nor one feature another. Only the page's start
/// has the list of them.
fn features_apart(ui: &Path) -> Result {
    let studio = ui.join("src/studio");
    let all = studio.join("features");
    let mut files = Vec::new();
    list(&studio, &mut files)?;
    for file in files {
        let code = ["ts", "tsx", "js", "css"];
        if !file
            .extension()
            .is_some_and(|e| code.iter().any(|c| e == *c))
        {
            continue;
        }
        let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let own = file.strip_prefix(&all).ok().and_then(|f| f.iter().next());
        for path in imports(&text) {
            let target = resolve(file.parent().unwrap_or(ui), path);
            let Ok(within) = target.strip_prefix(&all) else {
                continue;
            };
            let fine = match own {
                // The list itself, which is the only file that is in no feature's folder.
                Some(_) if file.parent() == Some(&all) => true,
                Some(own) => within.iter().next() == Some(own),
                None => file == studio.join("main.tsx") && within.as_os_str().is_empty(),
            };
            if !fine {
                return Err(format!(
                    "{} must not import {path} (see PLAN-FEATURES.md, 2.4)",
                    file.display()
                ));
            }
        }
    }
    Ok(())
}

/// The relative paths that a script or a style sheet imports.
fn imports(text: &str) -> impl Iterator<Item = &str> {
    let pieces: Vec<&str> = text.split('"').collect();
    let asked = |before: &str| {
        let before = before.trim_end().trim_end_matches('(').trim_end();
        ["from", "import"].iter().any(|word| before.ends_with(word))
    };
    let found: Vec<&str> = pieces
        .windows(2)
        .filter(|pair| asked(pair[0]) && pair[1].starts_with('.'))
        .map(|pair| pair[1])
        .collect();
    found.into_iter()
}

/// Where a relative path leads from a folder, whether there is anything or not.
fn resolve(from: &Path, path: &str) -> PathBuf {
    let mut at = from.to_path_buf();
    for part in path.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                at.pop();
            }
            name => at.push(name),
        }
    }
    at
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

/// Copies the repository, but for some folders. What builds have made in the copy stays.
fn copy(copy: &Path, without: &[&str]) -> Result {
    let mut git = Command::new("git");
    git.current_dir(root());
    git.args(["ls-files", "-z", "--cached", "--others"]);
    git.arg("--exclude-standard");
    let listed = String::from_utf8_lossy(&output(git)?).into_owned();
    let wanted: BTreeSet<&str> = listed
        .split('\0')
        .filter(|f| !f.is_empty() && root().join(f).is_file())
        .filter(|f| {
            !without
                .iter()
                .any(|folder| Path::new(f).starts_with(folder))
        })
        .collect();

    fs::create_dir_all(copy).map_err(|e| format!("{}: {e}", copy.display()))?;
    let mut there = Vec::new();
    list(copy, &mut there)?;
    for file in there {
        let name = file.strip_prefix(copy).unwrap_or(&file).to_string_lossy();
        if !wanted.contains(name.replace('\\', "/").as_str()) {
            fs::remove_file(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        }
    }
    // Cargo reads any folder in `crates` as one of the workspace's, even an empty one.
    let left = without.iter().map(|f| copy.join(f));
    for folder in left.filter(|f| f.exists()) {
        fs::remove_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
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
    Ok(())
}

/// Copies the repository without the studio, then builds and tests all of Tern from the copy.
pub fn alone() -> Result {
    let to = root().join("target/alone");
    copy(&to, &FOLDERS)?;
    // The copy's own tool, so its paths are the copy's.
    for args in [&["setup"][..], &["test"], &["web", "--pack"]] {
        let mut command = cargo();
        command.current_dir(&to).env_remove("CARGO_TARGET_DIR");
        let tool = ["run", "--quiet", "--package", "xtask", "--"];
        run(command, tool.iter().chain(args))?;
    }
    println!("Tern builds and passes its tests without the studio");
    Ok(())
}
