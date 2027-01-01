//! What the page knows of the effects without asking a synth, written by `cargo xtask gen`.

use tern_engine::{FxOrder, layout};
use tern_session::param_info;

fn typescript() -> String {
    let layout = layout();
    let mut kinds = Vec::new();
    for id in FxOrder::names_by_default() {
        let prefix = format!("fx.{id}.");
        let its = layout.params.iter().filter(|p| p.id.starts_with(&prefix));
        let params: Vec<_> = its
            .map(|p| {
                let mut info = param_info(
                    p,
                    if p.id.ends_with(".on") {
                        1.0
                    } else {
                        p.default
                    },
                );
                // FX are the synth's own, and these are not in it.
                info.name = info.name.trim_start_matches("FX ").to_owned();
                info
            })
            .collect();
        let name = params[0].name.trim_end_matches(" On");
        let params: Vec<String> = params
            .iter()
            .map(|p| format!("      {},\n", serde_json::to_string(p).unwrap()))
            .collect();
        kinds.push(format!(
            "  {{\n    id: {id:?},\n    name: {name:?},\n    params: [\n{}    ],\n  }},\n",
            params.concat()
        ));
    }
    format!(
        "// Written by `cargo xtask gen` from crates/engine. Do not edit.\n\n\
         import type {{ ParamInfo }} from \"../../generated/protocol\";\n\n\
         /** Every effect there is, with its parameters as they are at first. */\n\
         export const EFFECTS: readonly {{ id: string; name: string; params: readonly ParamInfo[] }}[] = [\n{}];\n",
        kinds.concat()
    )
}

#[test]
fn generated_types_of_the_effects_are_current() {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../ui/src/studio/generated/effects.ts"
    );
    let now = typescript();
    if std::env::var_os("TERN_WRITE_TYPES").is_some() {
        std::fs::write(file, &now).unwrap();
    }
    let saved = std::fs::read_to_string(file).unwrap_or_default();
    assert!(
        saved.replace('\r', "") == now,
        "stale: run `cargo xtask gen`"
    );
}
