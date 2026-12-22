//! Running instances announce themselves in `~/.tern/instances`.

use std::{
    fs,
    io::{self, Write as _},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tern_protocol::InstanceInfo;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstanceFile {
    pub port: u16,
    pub pid: u32,
    pub token: String,
    pub info: InstanceInfo,
}

pub(crate) fn instances_folder() -> io::Result<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .ok_or_else(|| io::Error::other("no home directory"))?;
    Ok(PathBuf::from(home).join(".tern").join("instances"))
}

impl InstanceFile {
    fn path(&self) -> io::Result<PathBuf> {
        Ok(instances_folder()?.join(format!("{}.json", self.info.id)))
    }

    /// Writes a new file, changing the ID until it is one nobody else has. Creating the file is
    /// the claim, because Tern and Tern Dev are separate DLLs that share a process but no memory.
    pub(crate) fn claim(&mut self) -> io::Result<()> {
        fs::create_dir_all(instances_folder()?)?;
        let wanted = self.info.id.clone();
        let mut attempt = 1;
        loop {
            match fs::File::create_new(self.path()?) {
                Ok(mut file) => return file.write_all(&serde_json::to_vec_pretty(self)?),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    // A killed process leaves its file behind. Take the name back.
                    if self.holder_is_gone()? && fs::remove_file(self.path()?).is_ok() {
                        continue;
                    }
                    attempt += 1;
                    self.info.id = format!("{wanted}-{attempt}");
                }
                Err(e) => return Err(e),
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn leave_behind(&self) {
        fs::write(self.path().unwrap(), serde_json::to_vec(self).unwrap()).unwrap();
    }

    /// We listen on our port already, so a file naming it is left over. False while a file is still
    /// being written, so a new claim is never taken away.
    fn holder_is_gone(&self) -> io::Result<bool> {
        let bytes = fs::read(self.path()?).unwrap_or_default();
        let holder = serde_json::from_slice::<Self>(&bytes);
        Ok(holder.is_ok_and(|h| h.port == self.port || !h.is_alive()))
    }

    pub(crate) fn remove(&self) {
        if let Ok(path) = self.path() {
            let _ = fs::remove_file(path);
        }
    }

    fn is_alive(&self) -> bool {
        let address = SocketAddr::from(([127, 0, 0, 1], self.port));
        TcpStream::connect_timeout(&address, Duration::from_millis(200)).is_ok()
    }
}

/// The checkout or worktree holding `from`.
pub fn worktree_root(from: &Path) -> Option<PathBuf> {
    // In a worktree `.git` is a file, so only ask whether it exists.
    let found = from.ancestors().find(|dir| dir.join(".git").exists());
    found.map(Path::to_owned)
}

fn same_folder(a: &str, b: &str) -> bool {
    let plain = |p: &str| p.replace('\\', "/").trim_end_matches('/').to_lowercase();
    plain(a) == plain(b)
}

/// Picks the instance a command is for: the one named, else the one from this worktree. Inside
/// a worktree, another worktree's synth is never picked by itself, so agents working side by side
/// cannot change each other's sound.
pub fn choose(
    found: &[InstanceFile],
    wanted: Option<&str>,
    here: Option<&str>,
) -> Result<InstanceFile, String> {
    let matches = |f: &&InstanceFile| match (wanted, here) {
        (Some(id), _) => f.info.id == id,
        (None, Some(here)) => same_folder(&f.info.worktree, here),
        (None, None) => true,
    };
    let picked: Vec<&InstanceFile> = found.iter().filter(matches).collect();
    if let [one] = picked[..] {
        return Ok(one.clone());
    }
    let names = |list: &[&InstanceFile]| {
        let ids: Vec<_> = list.iter().map(|f| f.info.id.as_str()).collect();
        ids.join(", ")
    };
    let all: Vec<&InstanceFile> = found.iter().collect();
    Err(match wanted {
        Some(id) => format!("no running instance `{id}`; run `tern ls`"),
        None if found.is_empty() => {
            "no running instance; load Tern in Live or run `cargo xtask dev`".into()
        }
        None if picked.is_empty() => format!(
            "no instance from this worktree; choose one with -i: {}",
            names(&all)
        ),
        None => format!("several instances, choose one with -i: {}", names(&picked)),
    })
}

/// All announced instances that still accept connections. Files left by a crash are skipped.
pub fn list_instances() -> Vec<InstanceFile> {
    let Ok(entries) = instances_folder().and_then(fs::read_dir) else {
        return Vec::new();
    };
    let mut found: Vec<InstanceFile> = entries
        .flatten()
        .filter_map(|e| fs::read(e.path()).ok())
        .filter_map(|bytes| serde_json::from_slice(&bytes).ok())
        .filter(InstanceFile::is_alive)
        .collect();
    found.sort_by(|a, b| a.info.id.cmp(&b.info.id));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(id: &str, worktree: &str) -> InstanceFile {
        InstanceFile {
            port: 0,
            pid: 0,
            token: String::new(),
            info: InstanceInfo {
                id: id.into(),
                product: String::new(),
                version: String::new(),
                branch: String::new(),
                commit: String::new(),
                worktree: worktree.into(),
            },
        }
    }

    #[test]
    fn a_command_stays_in_its_worktree() {
        let found = [instance("a", r"C:\w\A"), instance("b", r"C:\w\b")];
        let pick = |wanted, here| choose(&found, wanted, here).map(|f| f.info.id);
        assert_eq!(pick(None, Some("c:/w/a")), Ok("a".into()));
        assert_eq!(pick(None, Some(r"C:\w\b")), Ok("b".into()));
        assert_eq!(pick(Some("b"), Some(r"C:\w\A")), Ok("b".into()));
        // Never fall back to someone else's synth.
        let other = choose(&found[..1], None, Some(r"C:\w\b")).unwrap_err();
        assert!(other.contains("choose one with -i: a"), "{other}");
        assert!(pick(None, None).unwrap_err().contains("a, b"));
        assert!(pick(Some("z"), None).is_err());
        assert!(choose(&[], None, None).unwrap_err().contains("xtask dev"));
    }
}
