//! `tern-test-host <plugin.dll> [--stress]`: loads the plugin the way a DAW does and checks it.
//!
//! Passing here does not prove it works in Live. It catches crashes and broken behaviour early.

#[cfg(windows)]
mod checks;
#[cfg(windows)]
use tern_test_host::{com, plugin};
#[cfg(windows)]
mod window;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    checks::main()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("the test host only runs on Windows");
}
