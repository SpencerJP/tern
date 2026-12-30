//! `cargo xtask`: every build, test and install command for this repository.

mod build;
mod checks;
mod dev;
mod qr;
mod speed;
mod studio;
mod util;
mod web;

use std::process::ExitCode;

const USAGE: &str = "\
cargo xtask <command>

  setup               check prerequisites and install UI packages
  dev [--mute] [--no-open] [--lan]
                      the synth and UI without Ableton, reloading as you edit
                      (--lan also serves phones and tablets on your network)
  speed [--lan]       time the synth in a browser, this computer's or a phone's
  speed --pack        write that page to target/speed-page, for a web host
  web                 the synth wholly in a browser, served to this computer
  web --pack          write it to target/web, for a web host
  studio              the synth and the studio in a browser, served to this computer
  studio --pack       write both to target/web, for a web host
  studio --test       that, then run the studio's guide for scripts in a browser
  studio --without <feature>
                      build that page in a copy with a feature taken out
  ui                  start the UI dev server (for Tern Dev, or a browser)
  gen                 rewrite the UI's types from the Rust protocol
  check               formatting, lints, TypeScript types, dependency rules
  test                unit tests, then the plugin loaded in a test host
  alone               build and test Tern with the studio's code taken out (slow)
  bench               CPU cost against the budgets (release build)
  bundle [--dev]      build the plugin into dist/vst3/
  install [--dev]     bundle, then copy to the folder Live scans
  vst3-dir [folder]   show or set the folder that install copies to
  soak [minutes]      random input to the engine for a long time (default 10)
  validate            run pluginval on the bundle";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        ["setup"] => checks::setup(),
        ["ui"] => build::ui(),
        ["dev", flags @ ..]
            if flags
                .iter()
                .all(|f| matches!(*f, "--mute" | "--no-open" | "--lan")) =>
        {
            dev::dev(dev::Options {
                mute: flags.contains(&"--mute"),
                open: !flags.contains(&"--no-open"),
                lan: flags.contains(&"--lan"),
            })
        }
        ["speed"] => speed::speed(false),
        ["speed", "--lan"] => speed::speed(true),
        ["speed", "--pack"] => speed::pack(),
        ["web"] => web::serve(),
        ["web", "--pack"] => web::pack(),
        ["studio"] => studio::serve(),
        ["studio", "--pack"] => studio::pack(),
        ["studio", "--test"] => studio::try_guide(),
        ["studio", "--without", feature] => studio::without(feature),
        ["gen"] => build::gen_types(),
        ["check"] => checks::check(),
        ["test"] => checks::test(),
        ["alone"] => studio::alone(),
        ["bench"] => checks::bench(),
        ["bundle"] => build::bundle(false).map(drop),
        ["bundle", "--dev"] => build::bundle(true).map(drop),
        ["install"] => build::install(false),
        ["install", "--dev"] => build::install(true),
        ["vst3-dir"] => build::vst3_dir(None),
        ["vst3-dir", folder] => build::vst3_dir(Some(folder)),
        ["soak"] => checks::soak("10"),
        ["soak", minutes] => checks::soak(minutes),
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
