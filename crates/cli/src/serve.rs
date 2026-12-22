//! `tern serve`: the standalone synth for this checkout.

use std::{path::PathBuf, process::Command};

use tern_host_dev::Options;
use tern_protocol::InstanceInfo;

use crate::Failure;

pub struct Settings {
    pub port: u16,
    pub session: Option<PathBuf>,
    pub mute: bool,
    pub lan: bool,
    pub until_stdin_closes: bool,
}

fn git(folder: &std::path::Path, args: &[&str]) -> String {
    let output = Command::new("git").args(args).current_dir(folder).output();
    match output {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_owned(),
        _ => "unknown".into(),
    }
}

pub fn serve(settings: Settings, worktree: Option<PathBuf>) -> Result<(), Failure> {
    let folder = match worktree {
        Some(folder) => folder,
        None => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let info = InstanceInfo {
        id: format!("dev-{name}"),
        product: "Tern (dev)".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        branch: git(&folder, &["rev-parse", "--abbrev-ref", "HEAD"]),
        commit: git(&folder, &["rev-parse", "--short", "HEAD"]),
        worktree: folder.display().to_string(),
    };
    let session = settings.session.unwrap_or_else(|| folder.join(".tern-dev"));
    tern_host_dev::run(Options {
        session,
        port: settings.port,
        mute: settings.mute,
        lan: settings.lan,
        until_stdin_closes: settings.until_stdin_closes,
        info,
    })?;
    Ok(())
}
