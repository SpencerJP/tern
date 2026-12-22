//! Presets: patch files in one folder, by name.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The built-in preset that puts everything back to its default.
pub const INIT: &str = "Init";

/// `~/.tern/presets`.
pub fn default_folder() -> Option<PathBuf> {
    let instances = crate::discovery::instances_folder().ok()?;
    Some(instances.parent()?.join("presets"))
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
        || name.chars().count() > crate::server::MAX_NAME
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

fn file(folder: &Path, name: &str) -> Result<PathBuf, String> {
    check_name(name)?;
    Ok(folder.join(format!("{name}.json")))
}

/// `Init` first, then the saved presets by name.
pub fn list(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let json = path.extension().is_some_and(|e| e == "json");
            let name = path.file_stem()?.to_str()?.to_owned();
            (json && check_name(&name).is_ok() && !name.eq_ignore_ascii_case(INIT)).then_some(name)
        })
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.insert(0, INIT.to_owned());
    names
}

/// The patch text of a preset.
pub fn read(folder: &Path, name: &str) -> Result<String, String> {
    if name.eq_ignore_ascii_case(INIT) {
        return Ok(format!("{{\"format\":1,\"name\":\"{INIT}\"}}"));
    }
    let path = file(folder, name)?;
    fs::read_to_string(&path).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => format!("there is no preset called \"{name}\""),
        _ => format!("cannot read preset \"{name}\": {e}"),
    })
}

pub fn write(folder: &Path, name: &str, text: &str) -> Result<(), String> {
    if name.eq_ignore_ascii_case(INIT) {
        return Err(format!("\"{INIT}\" is built in; save under another name"));
    }
    let path = file(folder, name)?;
    let failed = |e: io::Error| format!("cannot save preset \"{name}\": {e}");
    fs::create_dir_all(folder).map_err(failed)?;
    // Written aside first, so a failure cannot leave half a preset in place of a good one.
    let aside = path.with_extension("tmp");
    fs::write(&aside, text).map_err(failed)?;
    fs::rename(&aside, &path).map_err(failed)
}

pub fn remove(folder: &Path, name: &str) -> Result<(), String> {
    if name.eq_ignore_ascii_case(INIT) {
        return Err(format!("\"{INIT}\" is built in and cannot be deleted"));
    }
    fs::remove_file(file(folder, name)?).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => format!("there is no preset called \"{name}\""),
        _ => format!("cannot delete preset \"{name}\": {e}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_are_not_file_names_are_refused() {
        for bad in [
            "", " a", "a/b", "..", ".x", "a\\b", "c:d", "CON", "com1.x", "a?",
        ] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        for good in ["Lead", "Black Mass 2", "Ünïcode", "computer"] {
            assert!(check_name(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn saved_presets_are_listed_after_init_and_read_back() {
        let folder = std::env::temp_dir().join(format!("tern-presets-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(list(&folder), ["Init"]);
        write(&folder, "beta", "b").unwrap();
        write(&folder, "Alpha", "a").unwrap();
        write(&folder, "Alpha", "a2").unwrap();
        assert_eq!(list(&folder), ["Init", "Alpha", "beta"]);
        assert_eq!(read(&folder, "Alpha").unwrap(), "a2");
        assert!(read(&folder, "gamma").unwrap_err().contains("gamma"));
        assert!(write(&folder, "Init", "x").is_err());
        assert!(write(&folder, "../out", "x").is_err());
        remove(&folder, "beta").unwrap();
        assert_eq!(list(&folder), ["Init", "Alpha"]);
        assert!(remove(&folder, "beta").is_err());
        assert!(remove(&folder, "Init").is_err());
        fs::remove_dir_all(&folder).unwrap();
    }
}
