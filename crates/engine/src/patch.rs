//! The patch format: readable JSON, shared by presets and the CLI.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::params::{Param, Range, layout};

/// Raise this when the format changes, and add a migration with a test using an old file.
pub const FORMAT: u32 = 1;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub format: u32,
    #[serde(default)]
    pub name: String,
    /// Real units. Defaults are left out. Choices are written by name.
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    /// Modulation, LFOs, wavetables and effect order are kept as they are until the milestones
    /// that use them.
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

/// Reads a value for a parameter: a number, `true`/`false`, or a choice's name in any case.
pub fn parse_value(param: &Param, value: &Value) -> Option<f32> {
    let number = match value {
        Value::Number(n) => n.as_f64()? as f32,
        Value::Bool(b) => f32::from(u8::from(*b)),
        Value::String(s) => {
            let choices = param.desc.range.choices();
            let position = choices.iter().position(|c| c.eq_ignore_ascii_case(s));
            match position {
                Some(i) => i as f32,
                None => s.trim().parse().ok()?,
            }
        }
        _ => return None,
    };
    number.is_finite().then_some(number)
}

/// How a value is written in a patch.
fn write_value(param: &Param, value: f32) -> Value {
    match param.desc.range {
        Range::Bool => Value::Bool(value >= 0.5),
        Range::Choice(names) => names
            .get(value as usize)
            .map_or(Value::Null, |name| Value::from(*name)),
        Range::Steps { .. } => Value::from(value as i64),
        // Six decimals hide the noise of `f32` without losing anything audible.
        _ => Value::from((f64::from(value) * 1e6).round() / 1e6),
    }
}

impl Patch {
    /// Never panics. Problems that leave the patch usable are returned as warnings.
    pub fn parse(text: &str) -> Result<(Self, Vec<String>), String> {
        let patch: Self = serde_json::from_str(text).map_err(|e| format!("not a patch: {e}"))?;
        let mut warnings = Vec::new();
        if patch.format == 0 {
            return Err("not a patch: format must be 1 or higher".into());
        }
        if patch.format > FORMAT {
            warnings.push(format!(
                "made by a newer version (format {}); some settings may be missing",
                patch.format
            ));
        }
        Ok((patch, warnings))
    }

    /// Every parameter's value, in list order.
    pub fn values(&self) -> (Vec<f32>, Vec<String>) {
        let layout = layout();
        let mut values = layout.defaults();
        let mut warnings = Vec::new();
        for (id, value) in &self.params {
            let Some(index) = layout.index_of(id) else {
                warnings.push(format!("unknown param \"{id}\" ignored"));
                continue;
            };
            let param = &layout.params[index];
            let Some(number) = parse_value(param, value) else {
                warnings.push(format!("{id}: cannot read {value}; using the default"));
                continue;
            };
            values[index] = param.desc.range.clamp(number);
            if values[index] != number {
                warnings.push(format!("{id}: {number} is out of range"));
            }
        }
        (values, warnings)
    }

    pub fn from_values(name: &str, values: &[f32]) -> Self {
        let params = layout()
            .params
            .iter()
            .zip(values)
            .filter(|(param, value)| **value != param.default)
            .map(|(param, value)| (param.id.clone(), write_value(param, *value)))
            .collect();
        Self {
            format: FORMAT,
            name: name.to_owned(),
            params,
            rest: BTreeMap::new(),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(id: &str) -> usize {
        layout().index_of(id).unwrap()
    }

    #[test]
    fn saving_and_loading_keeps_every_value() {
        let mut values = layout().defaults();
        values[index("master.gain")] = -12.5;
        values[index("osc2.on")] = 1.0;
        values[index("osc2.octave")] = -2.0;
        values[index("osc1.basic.shape")] = 2.0;
        values[index("env1.attack")] = 0.123;
        let patch = Patch::from_values("Test", &values);
        assert_eq!(patch.params.len(), 5, "defaults are left out");
        assert_eq!(patch.params["osc1.basic.shape"], "Square");
        let (loaded, warnings) = Patch::parse(&patch.to_json()).unwrap();
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(loaded.values(), (values, vec![]));
    }

    #[test]
    fn unknown_and_bad_values_warn_and_load_the_rest() {
        let text = r#"{"format": 9, "params": {
            "osc9.level": 1, "master.gain": 100, "env1.attack": [1], "osc1.level": 10
        }, "mod": []}"#;
        let (patch, warnings) = Patch::parse(text).unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let (values, warnings) = patch.values();
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert_eq!(values[index("master.gain")], 6.0);
        assert_eq!(values[index("osc1.level")], 10.0);
        assert!(patch.rest.contains_key("mod"), "kept for later versions");
    }

    #[test]
    fn broken_files_are_errors_not_crashes() {
        for text in [
            "",
            "{",
            "[]",
            "{}",
            r#"{"format": 0}"#,
            r#"{"format": "a"}"#,
        ] {
            assert!(Patch::parse(text).is_err(), "{text} was accepted");
        }
    }
}
