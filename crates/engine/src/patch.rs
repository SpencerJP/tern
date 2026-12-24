//! The patch format: readable JSON, shared by presets and the CLI.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    modulation::{self, Point, Route},
    params::{Param, Range, layout},
    rack::FxOrder,
    user_sample::UserSample,
    user_table::UserTable,
};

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

/// The key of the imported wavetables in a patch.
const TABLES: &str = "wavetables";
const SAMPLE: &str = "sample";

/// The keys of the modulation matrix and the drawn LFO shapes in a patch.
const MODS: &str = "mod";
const LFOS: &str = "lfos";

/// The key of the effects' order in a patch: their names, first to last.
const FX_ORDER: &str = "fx_order";

const TAGS: &str = "tags";

#[derive(Serialize, Deserialize)]
struct Drawn {
    points: Vec<Point>,
}

fn words(list: Option<&Value>) -> Vec<String> {
    let list = list.and_then(Value::as_array).into_iter().flatten();
    list.filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Where among the modulation sources a name such as `lfo1` is, if it is an LFO's.
pub fn lfo_source(name: &str) -> Option<usize> {
    name.strip_prefix("lfo")?;
    modulation::sources().iter().position(|s| s == name)
}

/// Which oscillator, from 0, a name such as `osc1` means.
pub fn table_slot(name: &str) -> Option<usize> {
    let number: usize = name.strip_prefix("osc")?.parse().ok()?;
    (1..=crate::modules::osc::SLOTS)
        .contains(&number)
        .then(|| number - 1)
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

/// Reads JSON, refusing numbers too big for the synth's precision. They would turn into
/// infinity, which cannot be written out again.
pub fn parse_json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    fn fits(value: &Value) -> bool {
        match value {
            Value::Number(n) => n.as_f64().is_some_and(|n| (n as f32).is_finite()),
            Value::Array(items) => items.iter().all(fits),
            Value::Object(entries) => entries.values().all(fits),
            _ => true,
        }
    }
    let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if !fits(&value) {
        return Err("a number is too big".into());
    }
    serde_json::from_value(value).map_err(|e| e.to_string())
}

impl Patch {
    /// Never panics. Problems that leave the patch usable are returned as warnings.
    pub fn parse(text: &str) -> Result<(Self, Vec<String>), String> {
        let patch: Self = parse_json(text).map_err(|e| format!("not a patch: {e}"))?;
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

    /// The imported wavetables, by oscillator number from 0, with a warning for each entry
    /// that cannot be read.
    pub fn tables(&self) -> (Vec<(usize, UserTable)>, Vec<String>) {
        let (mut found, mut warnings) = (Vec::new(), Vec::new());
        let entries = self.rest.get(TABLES).and_then(Value::as_object);
        for (slot, value) in entries.into_iter().flatten() {
            let table = serde_json::from_value::<UserTable>(value.clone());
            match (table_slot(slot), table) {
                (Some(osc), Ok(table)) => found.push((osc, table)),
                _ => warnings.push(format!("wavetable for \"{slot}\" ignored")),
            }
        }
        (found, warnings)
    }

    /// `osc` is from 0.
    pub fn set_table(&mut self, osc: usize, table: &UserTable) {
        let entry = self
            .rest
            .entry(TABLES.to_owned())
            .or_insert_with(|| Value::Object(Default::default()));
        if let (Some(map), Ok(value)) = (entry.as_object_mut(), serde_json::to_value(table)) {
            map.insert(format!("osc{}", osc + 1), value);
        }
    }

    /// The imported recording, with a warning if there is one that cannot be read.
    pub fn sample(&self) -> (Option<UserSample>, Vec<String>) {
        match self
            .rest
            .get(SAMPLE)
            .map(|v| serde_json::from_value(v.clone()))
        {
            Some(Ok(found)) => (Some(found), Vec::new()),
            Some(Err(_)) => (None, vec!["sample ignored".into()]),
            None => (None, Vec::new()),
        }
    }

    pub fn set_sample(&mut self, sample: Option<&UserSample>) {
        match sample.map(serde_json::to_value) {
            Some(Ok(value)) => self.rest.insert(SAMPLE.to_owned(), value),
            _ => self.rest.remove(SAMPLE),
        };
    }

    /// The modulation matrix, with a warning for each row that cannot be read.
    pub fn routes(&self) -> (Vec<Route>, Vec<String>) {
        let (mut found, mut warnings) = (Vec::new(), Vec::new());
        let rows = self.rest.get(MODS).and_then(Value::as_array);
        for row in rows.into_iter().flatten() {
            match serde_json::from_value(row.clone()) {
                Ok(route) => found.push(route),
                Err(e) => warnings.push(format!("modulation route ignored: {e}")),
            }
        }
        (found, warnings)
    }

    pub fn set_routes(&mut self, routes: &[Route]) {
        match serde_json::to_value(routes) {
            Ok(value) if !routes.is_empty() => self.rest.insert(MODS.to_owned(), value),
            _ => self.rest.remove(MODS),
        };
    }

    /// The effects' names in the order they run, or nothing for the usual order.
    pub fn fx_order(&self) -> (Vec<String>, Vec<String>) {
        let Some(value) = self.rest.get(FX_ORDER) else {
            return Default::default();
        };
        match serde_json::from_value::<Vec<String>>(value.clone()) {
            Ok(names) => {
                let (_, warnings) = FxOrder::from_names(&names);
                (names, warnings)
            }
            Err(e) => (Vec::new(), vec![format!("effect order ignored: {e}")]),
        }
    }

    pub fn set_fx_order(&mut self, names: &[String]) {
        match serde_json::to_value(names) {
            Ok(value) if !names.is_empty() => self.rest.insert(FX_ORDER.to_owned(), value),
            _ => self.rest.remove(FX_ORDER),
        };
    }

    /// Drawn LFO shapes by name, with a warning for each that cannot be read.
    pub fn lfos(&self) -> (BTreeMap<String, Vec<Point>>, Vec<String>) {
        let (mut found, mut warnings) = (BTreeMap::new(), Vec::new());
        let entries = self.rest.get(LFOS).and_then(Value::as_object);
        for (name, value) in entries.into_iter().flatten() {
            let drawn = serde_json::from_value::<Drawn>(value.clone());
            match (lfo_source(name), drawn) {
                (Some(_), Ok(drawn)) => {
                    found.insert(name.clone(), drawn.points);
                }
                _ => warnings.push(format!("shape for \"{name}\" ignored")),
            }
        }
        (found, warnings)
    }

    pub fn set_lfos(&mut self, lfos: &BTreeMap<String, Vec<Point>>) {
        let drawn: BTreeMap<&String, Drawn> = lfos
            .iter()
            .map(|(name, points)| {
                (
                    name,
                    Drawn {
                        points: points.clone(),
                    },
                )
            })
            .collect();
        match serde_json::to_value(drawn) {
            Ok(value) if !lfos.is_empty() => self.rest.insert(LFOS.to_owned(), value),
            _ => self.rest.remove(LFOS),
        };
    }

    /// The tags of a patch's text, without building the rest of it: a list of presets needs
    /// them for every file, and an imported wavetable makes a file large. Text that is not a
    /// patch has none.
    pub fn tags_in(text: &str) -> Vec<String> {
        #[derive(Deserialize)]
        struct Head {
            format: u32,
            #[serde(default)]
            tags: Value,
        }
        let head = serde_json::from_str::<Head>(text).ok();
        let list = head.filter(|h| h.format > 0).map(|h| h.tags);
        words(list.as_ref())
    }

    /// Words a preset is found by, such as "Bass".
    pub fn tags(&self) -> Vec<String> {
        words(self.rest.get(TAGS))
    }

    pub fn set_tags(&mut self, tags: &[String]) {
        if tags.is_empty() {
            self.rest.remove(TAGS);
        } else {
            self.rest
                .insert(TAGS.to_owned(), Value::from(tags.to_vec()));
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
    fn tags_are_read_without_the_rest_of_the_patch() {
        let text =
            r#"{"format":1,"params":{"a":1},"wavetables":{"osc1":[0.5]},"tags":["Bass",2,"Lead"]}"#;
        assert_eq!(Patch::tags_in(text), ["Bass", "Lead"]);
        assert_eq!(Patch::tags_in(text), Patch::parse(text).unwrap().0.tags());
        for none in [
            "",
            "[]",
            "{}",
            r#"{"format":0,"tags":["x"]}"#,
            r#"{"format":1}"#,
        ] {
            assert!(Patch::tags_in(none).is_empty(), "{none}");
        }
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
    fn imported_wavetables_are_saved_with_the_patch() {
        let table = UserTable::from_samples("mine", &[0.0, 1.0, 0.0, -1.0]).unwrap();
        let mut patch = Patch::from_values("T", &layout().defaults());
        patch.set_table(1, &table);
        let (loaded, _) = Patch::parse(&patch.to_json()).unwrap();
        assert_eq!(loaded.tables(), (vec![(1, table)], vec![]));
        let (bad, _) = Patch::parse(r#"{"format":1,"wavetables":{"osc9":{}}}"#).unwrap();
        assert_eq!(bad.tables().1.len(), 1);
    }

    #[test]
    fn modulation_and_shapes_are_saved_with_the_patch() {
        let routes = vec![Route {
            src: "lfo1".into(),
            dst: "osc1.fine".into(),
            amount: 0.25,
            bipolar: true,
            via: Some("modwheel".into()),
        }];
        let lfos = BTreeMap::from([("lfo2".to_owned(), vec![[0.0, 0.0, 0.0], [1.0, 1.0, 0.0]])]);
        let mut patch = Patch::from_values("T", &layout().defaults());
        patch.set_routes(&routes);
        patch.set_lfos(&lfos);
        let (loaded, _) = Patch::parse(&patch.to_json()).unwrap();
        assert_eq!(loaded.routes(), (routes, vec![]));
        assert_eq!(loaded.lfos(), (lfos, vec![]));
        let text = r#"{"format":1,"mod":[{"src":1}],"lfos":{"env1":{"points":[]}}}"#;
        let (bad, _) = Patch::parse(text).unwrap();
        assert_eq!((bad.routes().1.len(), bad.lfos().1.len()), (1, 1));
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
