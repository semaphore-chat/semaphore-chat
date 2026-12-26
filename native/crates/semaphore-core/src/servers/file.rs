//! `servers.json` on disk.

use super::{SERVERS_FILE, ServerList, VERSION, unsaved_lists};
use serde_json::Value;
use std::io::{self, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// The version a file's JSON claims.
fn version_of(value: &Value) -> Option<u64> {
    value.get("version")?.as_u64()
}

impl ServerList {
    /// Never fails. No file, or one that doesn't read, gives the list `last_server` makes (one
    /// `legacy` entry); a file that doesn't read is first set aside. A newer build's file, or one
    /// that can't be read or moved, is left alone: that list is never saved.
    pub fn load(data_dir: &Path, last_server: Option<&str>) -> Self {
        let path = data_dir.join(SERVERS_FILE);
        if let Some(kept) = unsaved_lists().get(data_dir) {
            let mut kept = kept.clone();
            // With no file there any more, there is nothing left to leave alone.
            kept.read_only &= path.exists();
            return kept;
        }
        let mut read_only = false;
        match std::fs::read(&path) {
            Ok(bytes) => {
                let value: Option<Value> = serde_json::from_slice(&bytes).ok();
                if value.as_ref().and_then(version_of) > Some(VERSION) {
                    log::warn!("servers.json is from a newer version: leaving it alone");
                    read_only = true;
                } else if let Some(list) = value
                    .filter(|value| version_of(value).is_some())
                    .and_then(|value| serde_json::from_value(value).ok())
                {
                    return list;
                } else {
                    match std::fs::rename(&path, data_dir.join("servers.json.corrupt")) {
                        Ok(()) => log::warn!(
                            "servers.json didn't read: kept as servers.json.corrupt, starting again"
                        ),
                        Err(error) => {
                            log::warn!("cannot set servers.json aside: {error}");
                            read_only = true;
                        }
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                log::warn!("cannot read servers.json: {error}");
                read_only = true;
            }
        }
        let mut list = Self {
            read_only,
            ..Self::default()
        };
        if let Some(url) = last_server {
            list.unsaved = list.follow(url);
        }
        list
    }

    /// Writes the list through a temporary file and a rename, readable by its owner only.
    /// Refuses when the file isn't this build's to write.
    pub fn save(&self, data_dir: &Path) -> io::Result<()> {
        let path = data_dir.join(SERVERS_FILE);
        // A newer build may have written the file since this list was loaded.
        let newer = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|value| version_of(&value))
            > Some(VERSION);
        if self.read_only || newer {
            return Err(io::Error::other(
                "servers.json is not this version's to write",
            ));
        }
        std::fs::create_dir_all(data_dir)?;
        let mut json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        json.push(b'\n');
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let temp = data_dir.join(format!(
            "{SERVERS_FILE}.tmp-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let written = (|| {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                options.mode(0o600);
            }
            let mut file = options.open(&temp)?;
            file.write_all(&json)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&temp, &path)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&temp);
        } else if let Ok(dir) = std::fs::File::open(data_dir) {
            // The rename itself. Not every platform can open a directory.
            let _ = dir.sync_all();
        }
        written
    }
}
