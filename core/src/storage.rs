//! Storage of JSON documents in named tables. File and in-memory backends.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// A store of JSON documents, grouped in tables and keyed by id.
pub trait Storage: Send + Sync {
    fn read(&self, table: &str, id: &str) -> io::Result<Option<String>>;
    fn write(&self, table: &str, id: &str, json: &str) -> io::Result<()>;
    fn delete(&self, table: &str, id: &str) -> io::Result<()>;
    /// Ids of every document in the table.
    fn list(&self, table: &str) -> io::Result<Vec<String>>;
}

fn invalid(e: serde_json::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}

/// Loads and parses one document.
pub fn load<T: DeserializeOwned>(s: &dyn Storage, table: &str, id: &str) -> io::Result<Option<T>> {
    match s.read(table, id)? {
        Some(json) => serde_json::from_str(&json).map(Some).map_err(invalid),
        None => Ok(None),
    }
}

/// Loads and parses every document in a table.
pub fn load_all<T: DeserializeOwned>(s: &dyn Storage, table: &str) -> io::Result<Vec<T>> {
    let mut out = Vec::new();
    for id in s.list(table)? {
        if let Some(v) = load(s, table, &id)? {
            out.push(v);
        }
    }
    Ok(out)
}

/// Saves one document as pretty JSON.
pub fn save<T: Serialize>(s: &dyn Storage, table: &str, id: &str, value: &T) -> io::Result<()> {
    s.write(table, id, &serde_json::to_string_pretty(value).map_err(invalid)?)
}

/// One `.json` file per document: `<root>/<table>/<id>.json`.
pub struct JsonFileStorage {
    root: PathBuf,
}

impl JsonFileStorage {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn path(&self, table: &str, id: &str) -> io::Result<PathBuf> {
        let ok = |s: &str| {
            !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && !s.starts_with('.')
        };
        if !ok(table) || !ok(id) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("bad storage key {table}/{id}")));
        }
        Ok(self.root.join(table).join(format!("{id}.json")))
    }
}

impl Storage for JsonFileStorage {
    fn read(&self, table: &str, id: &str) -> io::Result<Option<String>> {
        match std::fs::read_to_string(self.path(table, id)?) {
            Ok(s) => Ok(Some(s)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn write(&self, table: &str, id: &str, json: &str) -> io::Result<()> {
        let path = self.path(table, id)?;
        std::fs::create_dir_all(self.root.join(table))?;
        // Write to a temporary file first so a crash cannot leave half a document.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, &path)
    }

    fn delete(&self, table: &str, id: &str) -> io::Result<()> {
        match std::fs::remove_file(self.path(table, id)?) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    fn list(&self, table: &str) -> io::Result<Vec<String>> {
        let dir = match std::fs::read_dir(self.root.join(table)) {
            Ok(d) => d,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut ids = Vec::new();
        for entry in dir {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if let Some(id) = name.strip_suffix(".json") {
                ids.push(id.to_string());
            }
        }
        ids.sort();
        Ok(ids)
    }
}

/// Keeps everything in memory. For tests.
#[derive(Default)]
pub struct MemoryStorage {
    data: Mutex<BTreeMap<(String, String), String>>,
}

impl Storage for MemoryStorage {
    fn read(&self, table: &str, id: &str) -> io::Result<Option<String>> {
        Ok(self.data.lock().unwrap().get(&(table.into(), id.into())).cloned())
    }
    fn write(&self, table: &str, id: &str, json: &str) -> io::Result<()> {
        self.data.lock().unwrap().insert((table.into(), id.into()), json.into());
        Ok(())
    }
    fn delete(&self, table: &str, id: &str) -> io::Result<()> {
        self.data.lock().unwrap().remove(&(table.into(), id.into()));
        Ok(())
    }
    fn list(&self, table: &str) -> io::Result<Vec<String>> {
        Ok(self.data.lock().unwrap().keys().filter(|k| k.0 == table).map(|k| k.1.clone()).collect())
    }
}
