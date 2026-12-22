//! `cargo xtask`: every build, test and install command for this repository.

mod build;
mod checks;
mod util;

use std::process::ExitCode;

const USAGE: &str = "\
cargo xtask <command>

  setup               check prerequisites and install UI packages
  ui                  start the UI dev server (for Tern Dev, or a browser)
  check               formatting, lints, TypeScript types, dependency rules
  test                unit tests, then the plugin loaded in a test host
  bundle [--dev]      build the plugin into dist/vst3/
  install [--dev]     bundle, then copy to the folder Live scans
  vst3-dir [folder]   show or set the folder that install copies to
  validate            run pluginval on the bundle";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        ["setup"] => checks::setup(),
        ["ui"] => build::ui(),
        ["check"] => checks::check(),
        ["test"] => checks::test(),
        ["bundle"] => build::bundle(false).map(drop),
        ["bundle", "--dev"] => build::bundle(true).map(drop),
        ["install"] => build::install(false),
        ["install", "--dev"] => build::install(true),
        ["vst3-dir"] => build::vst3_dir(None),
        ["vst3-dir", folder] => build::vst3_dir(Some(folder)),
        ["validate"] => checks::validate(),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(1)
        }
    }
}
