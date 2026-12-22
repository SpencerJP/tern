//! Building the UI and the plugin, and installing it where Live looks.

use std::{
    fs, io,
    net::TcpListener,
    path::{Path, PathBuf},
};

use crate::util::{Result, cargo, pnpm, root, run};

/// The Vite port of this worktree. Chosen once and remembered, because `Tern Dev` has it built in.
fn saved_port() -> Result<Option<u16>> {
    let Ok(text) = fs::read_to_string(root().join(".tern-dev.json")) else {
        return Ok(None);
    };
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!(".tern-dev.json is invalid: {e}"))?;
    Ok(value["vite_port"].as_u64().and_then(|p| p.try_into().ok()))
}

fn is_free(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

fn pick_port() -> Result<u16> {
    let port = (5173..5273)
        .find(|p| is_free(*p))
        .ok_or("no free port between 5173 and 5272")?;
    let text = serde_json::json!({ "vite_port": port }).to_string();
    fs::write(root().join(".tern-dev.json"), text).map_err(|e| e.to_string())?;
    Ok(port)
}

pub fn ui() -> Result {
    let before = saved_port()?;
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
    let port = match saved_port()? {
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

pub fn install(dev: bool) -> Result {
    let bundle = bundle(dev)?;
    let home = std::env::var_os("USERPROFILE").ok_or("USERPROFILE is not set")?;
    let folder = Path::new(&home).join(".tern").join("vst3");
    let name = format!("{}.vst3", product(dev));
    let relative = Path::new(&name)
        .join("Contents")
        .join("x86_64-win")
        .join(&name);
    let (from, to) = (
        bundle.join("Contents").join("x86_64-win").join(&name),
        folder.join(relative),
    );
    copy(&from, &to)?;
    println!("installed {}", to.display());
    println!("Live's VST3 custom folder must be {}", folder.display());
    Ok(())
}

fn copy(from: &Path, to: &Path) -> Result {
    let folder = to.parent().ok_or("no parent folder")?;
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    match fs::copy(from, to) {
        Ok(_) => Ok(()),
        Err(error) if is_locked(&error) => Err(format!(
            "{} is in use. Close Live, then run again.",
            to.display()
        )),
        Err(error) => Err(format!("could not copy to {}: {error}", to.display())),
    }
}

/// Windows reports a loaded DLL as "access denied" or "used by another process".
fn is_locked(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(5 | 32 | 1224))
}
