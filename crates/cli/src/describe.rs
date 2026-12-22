//! `tern describe`: what exists, from the registry. Needs no running instance.

use serde_json::json;
use tern_engine::{Param, layout, modulation, registry::ModuleKind};

fn range(param: &Param) -> String {
    let range = param.desc.range;
    let choices = range.choices();
    if !choices.is_empty() {
        let default = choices.get(param.default as usize).unwrap_or(&"?");
        return format!("{}  default {default}", choices.join("|"));
    }
    let unit = param.desc.unit.symbol();
    let space = if unit.is_empty() { "" } else { " " };
    format!(
        "{} .. {}{space}{unit}  default {}",
        range.min(),
        range.max(),
        param.default
    )
}

fn as_json(param: &Param) -> serde_json::Value {
    let range = param.desc.range;
    json!({
        "id": param.id,
        "name": param.name,
        "min": range.min(),
        "max": range.max(),
        "default": param.default,
        "unit": param.desc.unit.symbol(),
        "choices": range.choices(),
    })
}

/// With no argument, an index. With a slot (`osc1`) or a module (`osc`), its parameters. With a
/// parameter ID, that one.
pub fn describe(what: Option<&str>, json: bool) -> Result<String, String> {
    let layout = layout();
    let Some(what) = what else {
        // One line per module, however many slots it has.
        let mut lines = Vec::new();
        for (i, s) in layout.slots.iter().enumerate() {
            let same = |other: &tern_engine::registry::ModuleDesc| other.id == s.module.id;
            if layout.slots[..i].iter().any(|o| same(o.module)) {
                continue;
            }
            let kind = match s.module.kind {
                ModuleKind::Global => "global",
                ModuleKind::Osc => "oscillator",
                ModuleKind::Filter => "filter",
                ModuleKind::ModSource => "modulation source",
                // All on one line below.
                ModuleKind::Effect => continue,
            };
            let count = s.module.params.len();
            let slots: Vec<&str> = layout
                .slots
                .iter()
                .filter(|o| same(o.module))
                .map(|o| o.prefix.as_str())
                .collect();
            lines.push(if json {
                slots
                    .iter()
                    .map(|id| json!({"id": id, "kind": kind, "params": count}).to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            } else {
                let ids = match slots.as_slice() {
                    [first, .., last] => format!("{first}..{last}"),
                    _ => s.prefix.clone(),
                };
                format!("{ids}  {kind}, {count} params")
            });
        }
        // Effects have one line between them, so the index stays short.
        let effects = layout
            .slots
            .iter()
            .filter(|s| s.module.kind == ModuleKind::Effect);
        if json {
            lines.extend(effects.map(|s| {
                let count = s.module.params.len();
                json!({"id": s.prefix, "kind": "effect", "params": count}).to_string()
            }));
        } else {
            let ids: Vec<&str> = effects.map(|s| s.prefix.as_str()).collect();
            lines.push(format!("effects: {}", ids.join(" ")));
        }
        return Ok(if json {
            format!("[{}]", lines.join(","))
        } else {
            format!(
                "{}\nmodulation sources: {}\nrun `tern describe <id>` for details",
                lines.join("\n"),
                modulation::sources().join(" ")
            )
        });
    };
    let matches: Vec<&Param> = layout
        .slots
        .iter()
        .flat_map(|s| {
            let params = &layout.params[s.first..s.first + s.module.params.len()];
            let whole = s.prefix == what || s.module.id == what;
            params.iter().filter(move |p| whole || p.id == what)
        })
        .collect();
    if matches.is_empty() {
        let ids = layout.params.iter().map(|p| p.id.as_str());
        let prefixes = layout.slots.iter().map(|s| s.prefix.as_str());
        let hint = tern_control::nearest(what, ids.chain(prefixes))
            .map(|best| format!("did you mean \"{best}\"?"))
            .unwrap_or_else(|| "run `tern describe` for the list".into());
        return Err(format!("nothing called \"{what}\"; {hint}"));
    }
    Ok(if json {
        let list: Vec<_> = matches.iter().map(|p| as_json(p)).collect();
        serde_json::Value::from(list).to_string()
    } else {
        let lines: Vec<String> = matches
            .iter()
            .map(|p| format!("{}  {}  {}", p.id, p.name, range(p)))
            .collect();
        lines.join("\n")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_is_short_and_details_are_on_request() {
        let index = describe(None, false).unwrap();
        assert!(index.lines().count() < 12, "{index}");
        assert!(index.contains("fx.delay"), "{index}");
        let slot = describe(Some("osc2"), false).unwrap();
        assert_eq!(slot.lines().count(), 19);
        let one = describe(Some("osc1.basic.shape"), false).unwrap();
        assert!(
            one.contains("Sine|Saw|Square|Triangle  default Saw"),
            "{one}"
        );
        let error = describe(Some("osc1.levle"), false).unwrap_err();
        assert!(error.contains("osc1.level"), "{error}");
    }
}
