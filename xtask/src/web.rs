//! `cargo xtask web`: builds the synth that runs wholly in a browser, as a folder for a web host,
//! and serves it to this computer.

use crate::{
    speed,
    util::{Result, pnpm, root, run},
};

const PORT: u16 = 5181;

/// Writes `target/web`: the UI, the engine and the audio worklet.
pub fn pack() -> Result {
    speed::build()?;
    let out = root().join("target/web");
    // Relative addresses, so the folder works wherever a host puts it.
    let build = ["exec", "vite", "build", "--mode", "web", "--base", "./"];
    let to = ["--outDir", "../target/web", "--emptyOutDir"];
    run(pnpm(), build.into_iter().chain(to))?;
    for (from, to) in [
        ("web/app/worklet.js", "worklet.js"),
        (
            "target/wasm32-unknown-unknown/release/tern_web.wasm",
            "tern.wasm",
        ),
    ] {
        std::fs::copy(root().join(from), out.join(to)).map_err(|e| format!("{from}: {e}"))?;
    }
    println!("{}", out.display());
    Ok(())
}

/// Serves the folder to this computer. A phone needs it on an https host, because browsers give
/// audio worklets to no other address but this computer's own.
pub fn serve() -> Result {
    pack()?;
    speed::serve(speed::folder(&root().join("target/web"))?, PORT, false)
}
