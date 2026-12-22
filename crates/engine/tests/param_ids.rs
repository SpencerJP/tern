//! Parameter IDs are stored in Live sets, so none may ever disappear or collide.
//! `tests/golden/param_ids/<module>.txt` records them, one file per module.

use std::{collections::HashMap, fs, path::PathBuf};

use tern_engine::{layout, registry::MODULES};

fn golden(module: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.join(format!("../../tests/golden/param_ids/{module}.txt"))
}

/// One line per parameter: the ID, and for choices the option names in order.
fn current(module: &str) -> Vec<String> {
    let layout = layout();
    let slots = layout.slots.iter().filter(|s| s.module.id == module);
    slots
        .flat_map(|s| &layout.params[s.first..s.first + s.module.params.len()])
        .map(|p| {
            let choices = p.desc.range.choices();
            if choices.is_empty() {
                p.id.clone()
            } else {
                format!("{} = {}", p.id, choices.join("|"))
            }
        })
        .collect()
}

#[test]
fn no_id_disappears_and_new_ones_are_recorded() {
    for module in MODULES {
        let path = golden(module.id);
        // Only a new module's file is ever written here. Existing ones are edited by hand.
        if std::env::var_os("TERN_RECORD_IDS").is_some() && !path.exists() {
            fs::write(&path, current(module.id).join("\n") + "\n").unwrap();
        }
        let recorded = fs::read_to_string(&path).unwrap_or_default();
        let now = current(module.id);
        for line in recorded.lines() {
            // A choice list may grow at the end, and nowhere else.
            let kept = now
                .iter()
                .any(|n| n == line || (line.contains(" = ") && n.starts_with(&format!("{line}|"))));
            assert!(kept, "{} was removed or changed: {line}", module.id);
        }
        for line in &now {
            assert!(
                recorded.lines().any(|r| r == line),
                "add to {}: {line}",
                path.display()
            );
        }
    }
}

#[test]
fn host_ids_do_not_collide() {
    // The same hash nice-plug 0.4.2 uses to make a host ID from the text ID.
    let hash = |id: &str| {
        let add = |h: u32, b: u8| h.wrapping_mul(31).wrapping_add(u32::from(b));
        id.bytes().fold(0u32, add) & !(1 << 31)
    };
    let mut seen = HashMap::new();
    let extra =
        (0..tern_engine::params::STRESS_PARAM_COUNT).map(tern_engine::params::stress_param_id);
    for id in layout().params.iter().map(|p| p.id.clone()).chain(extra) {
        if let Some(other) = seen.insert(hash(&id), id.clone()) {
            panic!("{id} and {other} get the same host ID");
        }
    }
}
