//! Running instances announce themselves in `~/.tern/instances`.

use std::{
    fs,
    io::{self, Write as _},
    net::{SocketAddr, TcpStream},
    path::PathBuf,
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

fn dir() -> io::Result<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .ok_or_else(|| io::Error::other("no home directory"))?;
    Ok(PathBuf::from(home).join(".tern").join("instances"))
}

impl InstanceFile {
    fn path(&self) -> io::Result<PathBuf> {
        Ok(dir()?.join(format!("{}.json", self.info.id)))
    }

    /// Writes a new file, changing the ID until it is one nobody else has. Creating the file is
    /// the claim, because Tern and Tern Dev are separate DLLs that share a process but no memory.
    pub(crate) fn claim(&mut self) -> io::Result<()> {
        fs::create_dir_all(dir()?)?;
        let wanted = self.info.id.clone();
        for attempt in 2.. {
            match fs::File::create_new(self.path()?) {
                Ok(mut file) => return file.write_all(&serde_json::to_vec_pretty(self)?),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    self.info.id = format!("{wanted}-{attempt}");
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!("the loop only ends by returning")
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

/// All announced instances that still accept connections. Files left by a crash are skipped.
pub fn list_instances() -> Vec<InstanceFile> {
    let Ok(entries) = dir().and_then(fs::read_dir) else {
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
