//! Presets: the ones built in, and the patches a host has saved, by name. A saved one takes the
//! place of a built-in preset of the same name until it is deleted.

use std::collections::BTreeMap;

use tern_engine::Patch;

use crate::factory::FACTORY;

/// The built-in preset that puts everything back to its default.
pub const INIT: &str = "Init";

/// Where a host keeps saved presets. Names reach it already checked.
pub trait Store: Send + Sync {
    /// The names of what is saved, in no order. Unusable ones are passed over.
    fn names(&self) -> Vec<String>;
    /// `None` if nothing is saved under this name.
    fn read(&self, name: &str) -> Result<Option<String>, String>;
    fn write(&self, name: &str, text: &str) -> Result<(), String>;
    /// False if nothing was saved under this name.
    fn remove(&self, name: &str) -> Result<bool, String>;
}

/// A name becomes a file name, so it must be one on any system.
pub fn check_name(name: &str) -> Result<(), String> {
    let reserved = ["con", "prn", "aux", "nul"];
    let lower = name.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or("").trim_end();
    let device = reserved.contains(&stem)
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    let bad = name.trim() != name
        || name.is_empty()
        || name.chars().count() > crate::MAX_NAME
        || name.starts_with('.')
        || name.ends_with('.')
        || name
            .chars()
            .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
        || device;
    if bad {
        return Err(format!(
            "\"{name}\" cannot be a preset name; avoid \\ / : * ? \" < > | and leading dots"
        ));
    }
    Ok(())
}

fn factory(name: &str) -> Option<&'static (&'static str, &'static str)> {
    FACTORY.iter().find(|(n, _)| n.eq_ignore_ascii_case(name))
}

fn saved(store: &dyn Store) -> Vec<String> {
    let usable = |name: &String| check_name(name).is_ok() && !name.eq_ignore_ascii_case(INIT);
    store.names().into_iter().filter(usable).collect()
}

/// `Init` first, then the built-in and saved presets together, by name.
pub fn list(store: &dyn Store) -> Vec<String> {
    let mut names = saved(store);
    let built_in = FACTORY.iter().map(|(name, _)| (*name).to_owned());
    let unsaved: Vec<String> = built_in
        .filter(|name| !names.iter().any(|n| n.eq_ignore_ascii_case(name)))
        .collect();
    names.extend(unsaved);
    names.sort_by_key(|n| n.to_lowercase());
    names.insert(0, INIT.to_owned());
    names
}

/// The presets that have no saved file, so cannot be deleted.
pub fn built_in(store: &dyn Store) -> Vec<String> {
    let saved = saved(store);
    let names = FACTORY.iter().map(|(name, _)| (*name).to_owned());
    names
        .filter(|name| !saved.iter().any(|n| n.eq_ignore_ascii_case(name)))
        .collect()
}

/// Each preset's tags, for those that have any. A file that cannot be read has none.
pub fn tags(store: &dyn Store) -> BTreeMap<String, Vec<String>> {
    let tagged = |name: String| {
        let (patch, _) = Patch::parse(&read(store, &name).ok()?).ok()?;
        let tags = patch.tags();
        (!tags.is_empty()).then_some((name, tags))
    };
    list(store).into_iter().filter_map(tagged).collect()
}

/// The patch text of a preset.
pub fn read(store: &dyn Store, name: &str) -> Result<String, String> {
    if name.eq_ignore_ascii_case(INIT) {
        return Ok(format!("{{\"format\":1,\"name\":\"{INIT}\"}}"));
    }
    check_name(name)?;
    if let Some(text) = store.read(name)? {
        return Ok(text);
    }
    factory(name)
        .map(|(_, text)| (*text).to_owned())
        .ok_or_else(|| format!("there is no preset called \"{name}\""))
}

pub fn write(store: &dyn Store, name: &str, text: &str) -> Result<(), String> {
    if name.eq_ignore_ascii_case(INIT) {
        return Err(format!("\"{INIT}\" is built in; save under another name"));
    }
    check_name(name)?;
    store.write(name, text)
}

pub fn remove(store: &dyn Store, name: &str) -> Result<(), String> {
    if name.eq_ignore_ascii_case(INIT) {
        return Err(format!("\"{INIT}\" is built in and cannot be deleted"));
    }
    check_name(name)?;
    if store.remove(name)? {
        return Ok(());
    }
    Err(match factory(name) {
        Some(_) => format!("\"{name}\" is built in and cannot be deleted"),
        None => format!("there is no preset called \"{name}\""),
    })
}
