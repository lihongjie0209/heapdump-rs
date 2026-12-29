//! Small atomic discovery registry. Heap data belongs in each independent database.
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use fs2::FileExt;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{CliError, Result};

/// A discovery record contains no heap objects or analysis results.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub database_path: PathBuf,
    pub source_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external: Option<heap_snapshot::ExternalSource>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_sha256: String,
    #[serde(with = "heap_model::u64_string")]
    pub source_size: u64,
    pub created_at: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Catalog {
    version: u32,
    entries: Vec<Entry>,
}

/// An OS-released lock serializes updates across CLI processes, not just threads.
pub struct LockedCatalog {
    directory: PathBuf,
    _lock: File,
    state: Catalog,
}

impl LockedCatalog {
    pub fn open(directory: &Path) -> Result<Self> {
        fs::create_dir_all(directory)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("catalog.lock"))?;
        lock.lock_exclusive()?;
        let path = directory.join("catalog.json");
        let state = if path.exists() {
            let mut content = String::new();
            File::open(path)?.read_to_string(&mut content)?;
            let state: Catalog = serde_json::from_str(&content).map_err(|error| {
                CliError::invalid(format!(
                    "catalog is corrupt; refusing to overwrite: {error}"
                ))
            })?;
            if state.version != 1 {
                return Err(CliError::invalid(format!(
                    "unsupported catalog version {}",
                    state.version
                )));
            }
            state
        } else {
            Catalog {
                version: 1,
                entries: Vec::new(),
            }
        };
        Ok(Self {
            directory: directory.to_path_buf(),
            _lock: lock,
            state,
        })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.state.entries
    }

    pub fn resolve(&self, selector: &str) -> Result<&Entry> {
        let matches: Vec<_> = self
            .state
            .entries
            .iter()
            .filter(|entry| entry.id == selector || entry.name == selector)
            .collect();
        match matches.as_slice() {
            [entry] => Ok(entry),
            [] => Err(CliError::not_found(format!(
                "no imported dump named {selector:?}"
            ))),
            _ => Err(CliError::invalid(
                "ambiguous dump selector; use its full ID",
            )),
        }
    }

    pub fn by_hash(&self, hash: &str) -> Option<&Entry> {
        self.state.entries.iter().find(|e| {
            e.external.as_ref().map_or(
                e.source_sha256.as_str(),
                heap_snapshot::ExternalSource::fingerprint,
            ) == hash
                && e.database_path.is_file()
        })
    }

    pub fn ensure_name(&self, name: &str, replacing_id: Option<&str>) -> Result<()> {
        if name.trim().is_empty() {
            return Err(CliError::invalid("dump name cannot be empty"));
        }
        if self
            .state
            .entries
            .iter()
            .any(|e| (e.name == name || e.id == name) && Some(e.id.as_str()) != replacing_id)
        {
            return Err(CliError::conflict(format!(
                "dump name {name:?} is already registered"
            )));
        }
        Ok(())
    }

    pub fn insert(&mut self, entry: Entry) -> Result<()> {
        self.ensure_name(&entry.name, Some(&entry.id))?;
        self.state.entries.retain(|e| e.id != entry.id);
        self.state.entries.push(entry);
        self.save()
    }

    pub fn remove(&mut self, selector: &str) -> Result<Entry> {
        let entry = self.resolve(selector)?.clone();
        self.state.entries.retain(|e| e.id != entry.id);
        self.save()?;
        Ok(entry)
    }

    fn save(&self) -> Result<()> {
        let temporary = self
            .directory
            .join(format!("catalog-{}.tmp", Uuid::new_v4()));
        let result = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            serde_json::to_writer_pretty(&mut file, &self.state)?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            fs::rename(&temporary, self.directory.join("catalog.json"))?;
            // Sync the directory where supported so a successful update survives a crash.
            #[cfg(unix)]
            File::open(&self.directory)?.sync_all()?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }
}

pub fn default_directory() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(path).join("heapdump"));
    }
    #[cfg(windows)]
    if let Some(path) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(path).join("heapdump"));
    }
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|home| PathBuf::from(home).join(".local/share/heapdump"))
        .ok_or_else(|| CliError::invalid("set --catalog-dir or XDG_DATA_HOME"))
}

pub fn timestamp() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_secs().to_string())
        .unwrap_or_else(|_| "0".to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn entry(name: &str) -> Entry {
        Entry {
            id: Uuid::new_v4().to_string(),
            name: name.to_owned(),
            database_path: "dump.duckdb".into(),
            source_name: "dump.hprof".into(),
            external: None,
            source_sha256: "hash".into(),
            source_size: u64::MAX,
            created_at: timestamp(),
        }
    }

    #[test]
    fn registry_survives_reopen_and_preserves_u64() {
        let dir = tempdir().unwrap();
        let expected = entry("production");
        {
            let mut catalog = LockedCatalog::open(dir.path()).unwrap();
            catalog.insert(expected.clone()).unwrap();
        }
        let catalog = LockedCatalog::open(dir.path()).unwrap();
        assert_eq!(catalog.resolve("production").unwrap().id, expected.id);
        assert_eq!(catalog.entries()[0].source_size, u64::MAX);
        let text = fs::read_to_string(dir.path().join("catalog.json")).unwrap();
        assert!(text.contains("\"18446744073709551615\""));
    }

    #[test]
    fn duplicate_names_do_not_replace_another_entry() {
        let dir = tempdir().unwrap();
        let mut catalog = LockedCatalog::open(dir.path()).unwrap();
        catalog.insert(entry("prod")).unwrap();
        assert!(catalog.insert(entry("prod")).is_err());
        assert_eq!(catalog.entries().len(), 1);
    }

    #[test]
    fn corrupt_catalog_is_not_silently_replaced() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("catalog.json"), b"{broken").unwrap();
        assert!(LockedCatalog::open(dir.path()).is_err());
        assert_eq!(
            fs::read(dir.path().join("catalog.json")).unwrap(),
            b"{broken"
        );
    }

    #[test]
    fn unregister_does_not_remove_data() {
        let dir = tempdir().unwrap();
        let db = dir.path().join("dump.duckdb");
        fs::write(&db, b"retained").unwrap();
        let mut value = entry("prod");
        value.database_path = db.clone();
        let mut catalog = LockedCatalog::open(dir.path()).unwrap();
        catalog.insert(value).unwrap();
        catalog.remove("prod").unwrap();
        assert!(db.exists());
        assert!(catalog.entries().is_empty());
    }
}
