//! Every control tells a newcomer what it does.

#[test]
fn every_parameter_has_a_tooltip() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ui/src/help.ts");
    let help = std::fs::read_to_string(file).unwrap_or_default();
    let missing: Vec<String> = tern_engine::layout()
        .params
        .iter()
        // Dummies that only a test build of the plugin adds.
        .filter(|p| !p.id.starts_with("test."))
        .map(|p| {
            // "osc2.level" is under "osc.level".
            let (slot, rest) = p.id.split_once('.').unwrap_or((&p.id, ""));
            let slot = slot.trim_end_matches(|c: char| c.is_ascii_digit());
            format!("{slot}.{rest}")
        })
        .filter(|key| !help.contains(&format!("\n  \"{key}\": \"")))
        .collect();
    assert!(
        missing.is_empty(),
        "add these to ui/src/help.ts: {missing:?}"
    );
}
