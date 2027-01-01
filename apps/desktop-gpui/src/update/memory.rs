//! What must be known after the app started again, in `update.json`. The versions up to 0.4 wrote the same file: the first start of this app is
//! often the end of an update one of them began.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// An update that was being installed when the app went away.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub from: String,
    pub version: String,
    pub notes: Option<String>,
    /// The document that was open.
    pub doc: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Memory(pub PathBuf);

impl Memory {
    fn read(&self) -> Map<String, Value> {
        let file = std::fs::read(&self.0).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        file.unwrap_or_default()
    }

    /// What is lost when it cannot be written does not matter enough to stop an update.
    fn change(&self, change: impl FnOnce(&mut Map<String, Value>)) {
        let mut file = self.read();
        change(&mut file);
        let write = || {
            let dir = self.0.parent().ok_or(std::io::ErrorKind::NotFound)?;
            std::fs::create_dir_all(dir)?;
            let mut new = tempfile::NamedTempFile::new_in(dir)?;
            serde_json::to_writer(&mut new, &file)?;
            new.as_file().sync_all()?;
            new.persist(&self.0)?;
            std::io::Result::Ok(())
        };
        if let Err(error) = write() {
            eprintln!("cannot write update.json: {error}");
        }
    }

    /// The version the user was told about last.
    pub fn announced(&self) -> Option<String> {
        self.read().get("announced")?.as_str().map(str::to_owned)
    }

    pub fn announce(&self, version: &str) {
        self.change(|file| {
            file.insert("announced".into(), version.into());
        });
    }

    pub fn begin(&self, pending: &Pending) {
        self.change(|file| {
            file.insert("pending".into(), serde_json::to_value(pending).unwrap_or_default());
        });
    }

    /// Gives the update that was begun, once.
    pub fn take(&self) -> Option<Pending> {
        let pending = self.read().remove("pending")?;
        self.change(|file| {
            file.remove("pending");
        });
        serde_json::from_value(pending).ok()
    }
}
