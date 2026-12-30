//! Prerequisites, lints, tests and validation.

use std::process::Command;

use crate::{
    build,
    util::{Result, cargo, install_packages, pnpm, pnpm_program, root, run},
};

pub fn setup() -> Result {
    let tools = [
        ("node", "node", "install Node from https://nodejs.org"),
        ("pnpm", pnpm_program(), "run `npm install -g pnpm`"),
        ("git", "git", "run `winget install Git.Git`"),
    ];
    for (name, program, fix) in tools {
        let found = Command::new(program).arg("--version").output();
        if !found.is_ok_and(|o| o.status.success()) {
            return Err(format!("{name} is missing: {fix}"));
        }
        println!("ok {name}");
    }
    install_packages(&root().join("ui"))?;
    build::build_ui()?;
    println!("setup complete; try `cargo xtask test`");
    Ok(())
}

pub fn check() -> Result {
    dependency_rules()?;
    crate::studio::check()?;
    run(cargo(), ["fmt", "--all", "--check"])?;
    // Fails if the UI's generated types no longer match the Rust protocol.
    let types = ["test", "--quiet", "-p", "tern-protocol", "generated_types"];
    run(cargo(), types)?;
    run(pnpm(), ["check"])?;
    let strict = ["--", "-D", "warnings"];
    let all = ["clippy", "--workspace", "--all-targets"];
    run(cargo(), all.into_iter().chain(strict))?;
    let features = [
        "clippy",
        "-p",
        "tern-shell",
        "--features",
        "dev,stress-params",
    ];
    run(cargo(), features.into_iter().chain(strict))?;
    println!("check passed");
    Ok(())
}

/// Keeps the audio code free of I/O, and the plugin framework replaceable.
fn dependency_rules() -> Result {
    const IO: &[&str] = &[
        "cpal",
        "midir",
        "tungstenite",
        "nice-plug",
        "wry",
        "windows",
    ];
    const PLUGIN: &[&str] = &["nice-plug", "wry"];
    let rules = [
        ("tern-dsp", IO),
        ("tern-measure", IO),
        ("tern-engine", IO),
        ("tern-protocol", IO),
        // No sockets or random tokens: it also runs in a web page.
        ("tern-session", IO),
        ("tern-web", IO),
        ("tern-studio", IO),
        ("tern-control", PLUGIN),
        ("tern-cli", PLUGIN),
        ("tern-host-dev", PLUGIN),
    ];
    for (package, banned) in rules {
        let mut command = cargo();
        command.args(["tree", "-p", package, "-e", "normal", "--prefix", "none"]);
        let output = command.output().map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let name = line.split_whitespace().next().unwrap_or_default();
            if banned.contains(&name) {
                return Err(format!(
                    "{package} must not depend on {name} (see CLAUDE.md)"
                ));
            }
        }
    }
    Ok(())
}

pub fn test() -> Result {
    // The plugin embeds the built UI, and the host test loads it.
    build::build_ui()?;
    run(cargo(), ["test", "--workspace"])?;
    host_test(&[], "target", &[])?;
    // A separate target folder, so switching features does not rebuild everything each time.
    host_test(
        &["--features", "stress-params"],
        "target/stress",
        &["--stress"],
    )
}

pub fn bench() -> Result {
    let args = [
        "run",
        "--release",
        "-q",
        "-p",
        "tern-engine",
        "--example",
        "bench",
    ];
    run(cargo(), args)
}

/// Random input to the engine for this long, with allocation forbidden.
pub fn soak(minutes: &str) -> Result {
    let minutes: u64 = minutes
        .parse()
        .map_err(|_| "soak takes a number of minutes")?;
    let mut command = cargo();
    command.env("TERN_SOAK_SECONDS", (minutes * 60).to_string());
    let args = [
        "test",
        "--release",
        "-p",
        "tern-engine",
        "--test",
        "no_alloc",
        "soak",
        "--",
        "--ignored",
        "--nocapture",
    ];
    run(command, args)
}

fn host_test(features: &[&str], target: &str, host_args: &[&str]) -> Result {
    let build = ["build", "-p", "tern-shell", "--target-dir", target];
    run(cargo(), build.iter().chain(features))?;
    let dll = root().join(target).join("debug").join("tern.dll");
    let mut command = cargo();
    command.args(["run", "--quiet", "-p", "tern-test-host", "--"]);
    command.arg(dll);
    run(command, host_args)
}

pub fn validate() -> Result {
    let bundle = build::bundle(false)?;
    let local = root().join("tools").join("pluginval.exe");
    let program = if local.exists() {
        local
    } else {
        "pluginval".into()
    };
    let mut command = Command::new(program);
    command
        .args(["--strictness-level", "10", "--validate"])
        .arg(bundle);
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err("pluginval reported problems".into()),
        Err(_) => Err("pluginval was not found. Download it from \
            https://github.com/Tracktion/pluginval/releases and put pluginval.exe in tools/"
            .into()),
    }
}
