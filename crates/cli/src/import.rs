//! `tern import`: Serum 1 presets to patch files. See `tern-serum` for what carries over.

#[derive(Default)]
pub struct Import {
    /// A file when there is one preset, otherwise a folder. The user's presets when absent.
    pub output: Option<String>,
    pub serum: Option<String>,
    pub tables: Option<String>,
}

#[cfg(not(windows))]
pub fn run(_: &[String], _: Import, _: bool) -> Result<(), String> {
    Err("importing needs Serum on Windows".into())
}

#[cfg(windows)]
pub use windows::run;

#[cfg(windows)]
mod windows {
    use std::{
        collections::BTreeMap,
        fs,
        path::{Component, Path, PathBuf},
    };

    use tern_control::presets;
    use tern_serum::{Imported, Preset, host};

    use super::Import;
    use crate::wav;

    /// Every `.fxp` in a folder and the folders inside it.
    fn find(folder: &Path, found: &mut Vec<PathBuf>, depth: usize) {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        for path in entries.map(|e| e.path()) {
            if path.is_dir() && depth < 8 {
                find(&path, found, depth + 1);
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("fxp"))
            {
                found.push(path);
            }
        }
    }

    /// Serum keeps `Tables` next to `Presets`, so look upwards from the preset, then in the
    /// usual place.
    fn default_tables(preset: &Path) -> Option<PathBuf> {
        let near = preset.ancestors().map(|a| a.join("Tables"));
        let home = std::env::var_os("USERPROFILE")
            .map(|home| PathBuf::from(home).join(r"Documents\Xfer\Serum Presets\Tables"));
        near.chain(home).find(|folder| folder.is_dir())
    }

    fn read_table(folder: Option<&Path>, name: &str) -> Result<Vec<f32>, String> {
        // The name comes from the file, so it may not climb out of the folder.
        let inside = Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
        let folder = folder.filter(|_| inside).ok_or("no such table")?;
        let bytes = fs::read(folder.join(name)).map_err(|e| e.to_string())?;
        Ok(wav::decode(&bytes)?.left)
    }

    /// Noise samples sit in a folder beside the tables.
    fn read_noise(folder: Option<&Path>, name: &str) -> Result<tern_serum::Recording, String> {
        let inside = Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
        let folder = folder.filter(|_| inside).ok_or("no such sample")?;
        let folder = folder.with_file_name("Noises");
        let bytes = fs::read(folder.join(name)).map_err(|e| e.to_string())?;
        let audio = wav::decode(&bytes)?;
        Ok((audio.rate, audio.left, audio.right))
    }

    fn convert(
        serum: &host::Serum,
        path: &Path,
        tables: Option<&str>,
    ) -> Result<(String, Imported), String> {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let preset = Preset::parse(&bytes)?;
        let knobs = serum.knobs(&bytes)?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let name = name.trim().to_owned();
        let folder = tables.map(PathBuf::from).or_else(|| default_tables(path));
        let read = |table: &str| read_table(folder.as_deref(), table);
        let noise = |sample: &str| read_noise(folder.as_deref(), sample);
        let mut imported = tern_serum::import(&name, &preset, &knobs, &read, &noise)?;
        // Serum's folders are kinds of sound, such as "Bass".
        let kind = path.parent().and_then(Path::file_name);
        if let Some(kind) = kind.and_then(|k| k.to_str()).filter(|k| *k != "Presets") {
            imported.patch.set_tags(&[kind.to_owned()]);
        }
        Ok((name, imported))
    }

    fn print(name: &str, to: &Path, imported: &Imported) {
        println!("{name} -> {}", to.display());
        for (title, lines) in [
            ("left out", &imported.left_out),
            ("only approximate", &imported.approximated),
        ] {
            if !lines.is_empty() {
                println!("  {title}:");
                lines.iter().for_each(|line| println!("    {line}"));
            }
        }
    }

    pub fn run(paths: &[String], options: Import, json: bool) -> Result<(), String> {
        let mut found = Vec::new();
        for path in paths.iter().map(PathBuf::from) {
            if path.is_dir() {
                find(&path, &mut found, 0);
            } else {
                found.push(path);
            }
        }
        found.sort();
        if found.is_empty() {
            return Err("there are no .fxp files there".into());
        }
        let single = paths.len() == 1 && !Path::new(&paths[0]).is_dir();
        let folder = match &options.output {
            Some(output) => PathBuf::from(output),
            None => presets::default_folder().ok_or("there is no home folder")?,
        };
        let serum_path = options.serum.as_deref().unwrap_or(host::DEFAULT_PATH);
        let serum = host::Serum::open(Path::new(serum_path))?;

        let (mut done, mut failed) = (0, 0);
        let mut lost: BTreeMap<String, usize> = BTreeMap::new();
        let mut rows = Vec::new();
        for path in &found {
            let converted = convert(&serum, path, options.tables.as_deref());
            let saved = converted.and_then(|(name, imported)| {
                presets::check_name(&name)?;
                let to = match &options.output {
                    Some(output) if single => PathBuf::from(output),
                    _ => folder.join(format!("{name}.json")),
                };
                if to.exists() {
                    let shown = to.display();
                    return Err(format!("{shown} is already there; it was not replaced"));
                }
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                fs::write(&to, imported.patch.to_json()).map_err(|e| e.to_string())?;
                Ok((name, to, imported))
            });
            match saved {
                Ok((name, to, imported)) => {
                    done += 1;
                    for line in &imported.left_out {
                        *lost.entry(line.clone()).or_default() += 1;
                    }
                    if json {
                        rows.push(serde_json::json!({
                            "preset": name,
                            "file": to,
                            "left_out": imported.left_out,
                            "approximated": imported.approximated,
                        }));
                    } else if single {
                        print(&name, &to, &imported);
                    } else {
                        println!("{name}: {} left out", imported.left_out.len());
                    }
                }
                Err(e) => {
                    failed += 1;
                    eprintln!("{}: {e}", path.display());
                }
            }
        }
        if json {
            println!("{}", serde_json::Value::Array(rows));
        } else if !single {
            let shown = folder.display();
            println!("\nimported {done}, not imported {failed}, into {shown}");
            let mut common: Vec<_> = lost.into_iter().collect();
            common.sort_by_key(|entry| std::cmp::Reverse(entry.1));
            for (line, count) in common.into_iter().take(15) {
                println!("  {count:4} x {line}");
            }
        }
        if done == 0 {
            return Err("nothing was imported".into());
        }
        Ok(())
    }
}
