use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
};

pub type Result<T = ()> = std::result::Result<T, String>;

/// The repository (or worktree) this xtask was built from.
pub fn root() -> PathBuf {
    let xtask = Path::new(env!("CARGO_MANIFEST_DIR"));
    xtask
        .parent()
        .expect("xtask is inside the repository")
        .to_owned()
}

pub fn cargo() -> Command {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(root());
    command
}

/// pnpm is an .exe from its own installer, but a .cmd script when installed through npm.
pub fn pnpm_program() -> &'static str {
    let exe = Command::new("pnpm").arg("--version").output();
    if cfg!(windows) && exe.is_err() {
        "pnpm.cmd"
    } else {
        "pnpm"
    }
}

pub fn pnpm() -> Command {
    let mut command = Command::new(pnpm_program());
    command.current_dir(root().join("ui"));
    command
}

/// Installs the UI's packages. pnpm's own installer bundles an old Node and, judging by that,
/// silently leaves out native packages that Vite needs, so tell it which Node will run them.
pub fn install_packages(ui: &Path) -> Result {
    let node = Command::new("node").arg("--version").output();
    let node = node.map_err(|e| format!("could not run node: {e}"))?;
    let version = String::from_utf8_lossy(&node.stdout);
    let mut command = pnpm();
    command.current_dir(ui).env(
        "npm_config_node_version",
        version.trim().trim_start_matches('v'),
    );
    run(command, ["install"])
}

/// Runs a command, showing its output. Fails if it does.
pub fn run<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(mut command: Command, args: I) -> Result {
    command.args(args);
    let shown = describe(&command);
    let status = command
        .status()
        .map_err(|e| format!("could not run `{shown}`: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{shown}` failed"))
    }
}

fn describe(command: &Command) -> String {
    let program = Path::new(command.get_program()).file_stem();
    let mut words = vec![program.unwrap_or_default().to_string_lossy().into_owned()];
    words.extend(command.get_args().map(|a| a.to_string_lossy().into_owned()));
    words.join(" ")
}
