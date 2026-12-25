//! Building the UI and the plugin, and installing it where Live looks.

use std::{
    fs, io,
    net::TcpListener,
    path::{Path, PathBuf},
};

use crate::util::{Result, cargo, pnpm, root, run};

fn saved_ports() -> Result<serde_json::Map<String, serde_json::Value>> {
    let Ok(text) = fs::read_to_string(root().join(".tern-dev.json")) else {
        return Ok(Default::default());
    };
    serde_json::from_str(&text).map_err(|e| format!(".tern-dev.json is invalid: {e}"))
}

/// This worktree's ports are chosen once and remembered. `Tern Dev` has the UI's built in.
pub fn saved_port(key: &str) -> Result<Option<u16>> {
    let value = saved_ports()?.get(key).and_then(serde_json::Value::as_u64);
    Ok(value.and_then(|p| p.try_into().ok()))
}

pub fn save_port(key: &str, port: u16) -> Result {
    let mut ports = saved_ports()?;
    ports.insert(key.to_owned(), port.into());
    let text = serde_json::Value::from(ports).to_string();
    fs::write(root().join(".tern-dev.json"), text).map_err(|e| e.to_string())
}

pub fn is_free(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

fn pick_port() -> Result<u16> {
    let port = (5173..5273)
        .find(|p| is_free(*p))
        .ok_or("no free port between 5173 and 5272")?;
    save_port("vite_port", port)?;
    Ok(port)
}

pub fn ui() -> Result {
    let before = saved_port("vite_port")?;
    let port = match before {
        Some(port) if is_free(port) => port,
        _ => pick_port()?,
    };
    if before.is_some_and(|old| old != port) {
        println!("note: the UI port changed to {port}; run `cargo xtask install --dev` again");
    }
    let mut command = pnpm();
    command.env("TERN_VITE_PORT", port.to_string());
    run(command, ["dev"])
}

/// The UI files that the release plugin has embedded.
pub fn build_ui() -> Result {
    run(pnpm(), ["build"])
}

pub fn product(dev: bool) -> &'static str {
    if dev { "Tern Dev" } else { "Tern" }
}

/// Builds `dist/vst3/<name>.vst3` and returns its path.
pub fn bundle(dev: bool) -> Result<PathBuf> {
    let port = match saved_port("vite_port")? {
        Some(port) => port,
        None => pick_port()?,
    };
    if !dev {
        build_ui()?;
    }
    let mut command = cargo();
    command.env("TERN_VITE_PORT", port.to_string());
    let mut args = vec!["build", "--release", "--package", "tern-shell"];
    if dev {
        args.extend(["--features", "dev"]);
    }
    run(command, args)?;

    let name = format!("{}.vst3", product(dev));
    let bundle = root().join("dist").join("vst3").join(&name);
    let built = root().join("target").join("release").join("tern.dll");
    let binary = bundle.join("Contents").join("x86_64-win").join(&name);
    copy(&built, &binary)?;
    println!("built {}", bundle.display());
    Ok(bundle)
}

/// Settings for this user, shared by every worktree. Never committed: paths differ per computer.
fn config_file() -> Result<PathBuf> {
    let home = std::env::var_os("USERPROFILE").ok_or("USERPROFILE is not set")?;
    Ok(Path::new(&home).join(".tern").join("config.json"))
}

/// Where `install` puts the plugin: a folder that Live scans for VST3s.
fn install_dir() -> Result<PathBuf> {
    let file = config_file()?;
    let fallback = file.with_file_name("vst3");
    let Ok(text) = fs::read_to_string(&file) else {
        return Ok(fallback);
    };
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("{} is invalid: {e}", file.display()))?;
    Ok(value["vst3_dir"].as_str().map_or(fallback, PathBuf::from))
}

/// Shows the install folder, or remembers a new one.
pub fn vst3_dir(new: Option<&str>) -> Result {
    if let Some(folder) = new {
        if !Path::new(folder).is_absolute() {
            return Err(format!("give the full path, not {folder}"));
        }
        let file = config_file()?;
        let parent = file.parent().ok_or("no parent folder")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let text = serde_json::json!({ "vst3_dir": folder }).to_string();
        fs::write(&file, text).map_err(|e| e.to_string())?;
    }
    println!("install folder: {}", install_dir()?.display());
    Ok(())
}

pub fn install(dev: bool) -> Result {
    let bundle = bundle(dev)?;
    let folder = install_dir()?;
    let name = format!("{}.vst3", product(dev));
    let inside = Path::new("Contents").join("x86_64-win").join(&name);
    let to = folder.join(&name).join(&inside);
    copy(&bundle.join(inside), &to)?;
    println!("installed {}", to.display());
    println!("Live must scan {} for VST3 plugins", folder.display());
    Ok(())
}

fn copy(from: &Path, to: &Path) -> Result {
    let folder = to.parent().ok_or("no parent folder")?;
    fs::create_dir_all(folder).map_err(|e| explain(&e, to))?;
    fs::copy(from, to).map_err(|e| explain(&e, to))?;
    Ok(())
}

/// Turns Windows' file errors into what to do about them.
fn explain(error: &io::Error, to: &Path) -> String {
    let path = to.display();
    match error.raw_os_error() {
        // "Used by another process" and "has a mapped section open": the plugin is loaded.
        Some(32 | 1224) => format!("{path} is in use. Close Live, then run again."),
        // "Access denied" means either a loaded plugin or a folder we may not write to.
        Some(5) if to.exists() && is_writable(to.parent()) => {
            format!("{path} is in use. Close Live, then run again.")
        }
        Some(5) => format!(
            "no permission to write {path}. See \"Put it in Ableton\" in README.md for the \
             one-time admin command."
        ),
        _ => format!("could not copy to {path}: {error}"),
    }
}

fn is_writable(folder: Option<&Path>) -> bool {
    let Some(probe) = folder.map(|f| f.join(".tern-write-test")) else {
        return false;
    };
    let written = fs::write(&probe, []).is_ok();
    let _ = fs::remove_file(probe);
    written
}

/// Writes `ui/src/generated` from the Rust protocol types.
pub fn gen_types() -> Result {
    let mut command = cargo();
    command.env("TERN_WRITE_TYPES", "1");
    let args = [
        "test",
        "--quiet",
        "--package",
        "tern-protocol",
        "generated_types",
    ];
    run(command, args)?;
    crate::studio::gen_types()
}
