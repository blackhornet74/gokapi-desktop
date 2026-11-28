#[cfg(test)]
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Mutex;

use keyring::Entry;
use serde::{Deserialize, Serialize};

pub const SERVICE: &str = "io.github.blackhornet74.gokapi-desktop";
pub const SLOT_COUNT: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeySource {
    Keyring,
    File,
}

impl KeySource {
    pub fn as_str(self) -> &'static str {
        match self {
            KeySource::Keyring => "keyring",
            KeySource::File => "file",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredCredential {
    pub api_key: String,
    pub server_url: String,
    pub connection_revision: String,
}

pub trait CredentialStore: Send + Sync {
    fn save(&self, source: KeySource, slot: u8, record: &StoredCredential) -> Result<(), String>;
    fn load(&self, source: KeySource, slot: u8) -> Result<StoredCredential, String>;
}

pub struct SystemCredentialStore {
    data_dir: PathBuf,
}

impl SystemCredentialStore {
    pub fn new(data_dir: PathBuf) -> Self {
        Self { data_dir }
    }
}

fn validate_slot(slot: u8) -> Result<(), String> {
    if slot < SLOT_COUNT {
        Ok(())
    } else {
        Err(format!("invalid credential slot {slot}"))
    }
}

fn keyring_entry(slot: u8) -> Result<Entry, String> {
    validate_slot(slot)?;
    Entry::new(SERVICE, &format!("api-key-v2-slot-{slot}")).map_err(|error| error.to_string())
}

fn file_path(data_dir: &Path, slot: u8) -> PathBuf {
    data_dir.join(format!("api-key-v2-slot-{slot}.json"))
}

fn write_exclusive(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))?;
    }
    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    #[cfg(unix)]
    {
        if let Some(parent) = path.parent() {
            if let Ok(directory) = fs::File::open(parent) {
                let _ = directory.sync_all();
            }
        }
    }
    Ok(())
}

impl CredentialStore for SystemCredentialStore {
    fn save(&self, source: KeySource, slot: u8, record: &StoredCredential) -> Result<(), String> {
        validate_slot(slot)?;
        let serialized = serde_json::to_string(record).map_err(|error| error.to_string())?;
        match source {
            KeySource::Keyring => keyring_entry(slot)?
                .set_password(&serialized)
                .map_err(|error| error.to_string()),
            KeySource::File => {
                write_exclusive(&file_path(&self.data_dir, slot), serialized.as_bytes())
                    .map_err(|error| error.to_string())
            }
        }
    }

    fn load(&self, source: KeySource, slot: u8) -> Result<StoredCredential, String> {
        validate_slot(slot)?;
        let serialized = match source {
            KeySource::Keyring => keyring_entry(slot)?
                .get_password()
                .map_err(|error| error.to_string())?,
            KeySource::File => fs::read_to_string(file_path(&self.data_dir, slot))
                .map_err(|error| error.to_string())?,
        };
        serde_json::from_str(&serialized).map_err(|error| error.to_string())
    }
}

/// Deterministic in-memory store used by tests and failure simulations.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryCredentialStore {
    records: Mutex<HashMap<(KeySource, u8), StoredCredential>>,
    keyring_unavailable: bool,
}

#[cfg(test)]
impl MemoryCredentialStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_keyring_unavailable() -> Self {
        Self {
            records: Mutex::new(HashMap::new()),
            keyring_unavailable: true,
        }
    }
}

#[cfg(test)]
impl CredentialStore for MemoryCredentialStore {
    fn save(&self, source: KeySource, slot: u8, record: &StoredCredential) -> Result<(), String> {
        if source == KeySource::Keyring && self.keyring_unavailable {
            return Err("simulated keyring unavailable".to_string());
        }
        validate_slot(slot)?;
        self.records
            .lock()
            .unwrap()
            .insert((source, slot), record.clone());
        Ok(())
    }

    fn load(&self, source: KeySource, slot: u8) -> Result<StoredCredential, String> {
        if source == KeySource::Keyring && self.keyring_unavailable {
            return Err("simulated keyring unavailable".to_string());
        }
        self.records
            .lock()
            .unwrap()
            .get(&(source, slot))
            .cloned()
            .ok_or_else(|| "credential record not found".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulates_an_unavailable_keyring_without_touching_files() {
        let store = MemoryCredentialStore::with_keyring_unavailable();
        let record = StoredCredential {
            api_key: "key".to_string(),
            server_url: "https://files.example.com/".to_string(),
            connection_revision: "revision".to_string(),
        };
        assert!(store.save(KeySource::Keyring, 0, &record).is_err());
        assert!(store.load(KeySource::Keyring, 0).is_err());
    }

    #[test]
    fn writes_and_rereads_a_file_record_exactly() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-credentials-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        let store = SystemCredentialStore::new(directory.clone());
        let record = StoredCredential {
            api_key: "test-key".to_string(),
            server_url: "https://files.example.com/".to_string(),
            connection_revision: "revision-a".to_string(),
        };

        store
            .save(KeySource::File, 1, &record)
            .expect("save file record");
        assert_eq!(store.load(KeySource::File, 1).unwrap(), record);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(file_path(&directory, 1))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        let _ = fs::remove_dir_all(directory);
    }
}
