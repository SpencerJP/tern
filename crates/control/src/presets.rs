//! Presets as patch files in one folder. The rules about them are in `tern_session::presets`.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use tern_session::presets::{self as rules, Store};
pub use tern_session::presets::{INIT, check_name};

/// `~/.tern/presets`.
pub fn default_folder() -> Option<PathBuf> {
    let instances = crate::discovery::instances_folder().ok()?;
    Some(instances.parent()?.join("presets"))
}

pub struct Folder(pub PathBuf);

impl Folder {
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(format!("{name}.json"))
    }
}

impl Store for Folder {
    fn names(&self) -> Vec<String> {
        fs::read_dir(&self.0)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let json = path.extension().is_some_and(|e| e == "json");
                let name = path.file_stem()?.to_str()?.to_owned();
                json.then_some(name)
            })
            .collect()
    }

    fn read(&self, name: &str) -> Result<Option<String>, String> {
        match fs::read_to_string(self.file(name)) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("cannot read preset \"{name}\": {e}")),
        }
    }

    fn write(&self, name: &str, text: &str) -> Result<(), String> {
        let path = self.file(name);
        let failed = |e: io::Error| format!("cannot save preset \"{name}\": {e}");
        fs::create_dir_all(&self.0).map_err(failed)?;
        // Written aside first, so a failure cannot leave half a preset in place of a good one.
        let aside = path.with_extension("tmp");
        fs::write(&aside, text).map_err(failed)?;
        fs::rename(&aside, &path).map_err(failed)
    }

    fn remove(&self, name: &str) -> Result<bool, String> {
        match fs::remove_file(self.file(name)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(format!("cannot delete preset \"{name}\": {e}")),
        }
    }
}

fn folder_of(folder: &Path) -> Folder {
    Folder(folder.to_owned())
}

pub fn list(folder: &Path) -> Vec<String> {
    rules::list(&folder_of(folder))
}

pub fn built_in(folder: &Path) -> Vec<String> {
    rules::built_in(&folder_of(folder))
}

pub fn tags(folder: &Path) -> BTreeMap<String, Vec<String>> {
    rules::tags(&folder_of(folder))
}

pub fn read(folder: &Path, name: &str) -> Result<String, String> {
    rules::read(&folder_of(folder), name)
}

pub fn write(folder: &Path, name: &str, text: &str) -> Result<(), String> {
    rules::write(&folder_of(folder), name, text)
}

pub fn remove(folder: &Path, name: &str) -> Result<(), String> {
    rules::remove(&folder_of(folder), name)
}

#[cfg(test)]
mod tests {
    use tern_session::FACTORY;

    use super::*;

    fn saved(folder: &Path) -> Vec<String> {
        let names = folder_of(folder).names().into_iter();
        names.filter(|n| check_name(n).is_ok()).collect()
    }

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
        assert_eq!(list(&folder).len(), 1 + FACTORY.len());
        let mine = |folder: &Path| saved(folder).len();
        write(&folder, "beta", "b").unwrap();
        write(&folder, "Alpha", "a").unwrap();
        write(&folder, "Alpha", "a2").unwrap();
        assert_eq!(list(&folder).len(), 3 + FACTORY.len());
        assert_eq!(list(&folder)[0], "Init");
        assert_eq!(mine(&folder), 2);
        assert_eq!(read(&folder, "Alpha").unwrap(), "a2");
        assert!(read(&folder, "gamma").unwrap_err().contains("gamma"));
        assert!(write(&folder, "Init", "x").is_err());
        assert!(write(&folder, "../out", "x").is_err());
        remove(&folder, "beta").unwrap();
        assert_eq!(mine(&folder), 1);
        assert!(remove(&folder, "beta").is_err());
        assert!(remove(&folder, "Init").is_err());
        // Saving over a built-in preset hides it, and deleting the file brings it back.
        let (name, original) = FACTORY[0];
        assert_eq!(read(&folder, name).unwrap(), original);
        assert!(remove(&folder, name).unwrap_err().contains("built in"));
        write(&folder, name, r#"{"format":1,"tags":["Mine"]}"#).unwrap();
        assert_eq!(tags(&folder)[name], ["Mine"]);
        assert!(!built_in(&folder).iter().any(|n| n == name));
        remove(&folder, name).unwrap();
        assert_eq!(read(&folder, name).unwrap(), original);
        fs::remove_dir_all(&folder).unwrap();
    }
}
