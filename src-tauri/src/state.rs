use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::credentials::{CredentialStore, KeySource, StoredCredential, SystemCredentialStore};
use crate::error::CommandError;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub server_url: String,
    pub days: i64,
    pub downloads: i64,
    pub language: String,
    #[serde(default = "default_refresh_seconds")]
    pub refresh_seconds: u32,
}

fn default_refresh_seconds() -> u32 {
    60
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            server_url: String::new(),
            days: 5,
            downloads: 0,
            language: "en".to_string(),
            refresh_seconds: default_refresh_seconds(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub name: String,
    pub url: String,
    pub time: String,
    #[serde(default)]
    pub downloads: i64,
    #[serde(default)]
    pub last_download: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub server_url: Option<String>,
    #[serde(default)]
    pub connection_revision: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ConnectionSnapshot {
    pub settings: Settings,
    pub server_url: String,
    pub connection_revision: String,
    pub source: KeySource,
    pub slot: u8,
    pub api_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionManifest {
    pub format_version: u32,
    pub settings: Settings,
    pub server_url: String,
    pub connection_revision: String,
    pub credential_source: KeySource,
    pub credential_slot: u8,
}

impl ConnectionManifest {
    pub fn from_snapshot(snapshot: &ConnectionSnapshot) -> Self {
        Self {
            format_version: 2,
            settings: snapshot.settings.clone(),
            server_url: snapshot.server_url.clone(),
            connection_revision: snapshot.connection_revision.clone(),
            credential_source: snapshot.source,
            credential_slot: snapshot.slot,
        }
    }

    fn validate(&self) -> Result<(), String> {
        if self.format_version != 2 {
            return Err(format!(
                "unsupported format version {}",
                self.format_version
            ));
        }
        if self.credential_slot >= 2 {
            return Err(format!("invalid credential slot {}", self.credential_slot));
        }
        if self.connection_revision.trim().is_empty() {
            return Err("empty connection revision".to_string());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryFile {
    format_version: u32,
    server_url: String,
    connection_revision: String,
    entries: Vec<HistoryEntry>,
}

#[derive(Debug, Clone)]
struct HistoryCache {
    server_url: String,
    connection_revision: String,
    entries: Vec<HistoryEntry>,
}

pub struct AppState {
    pub data_dir: PathBuf,
    credential_store: Arc<dyn CredentialStore>,
    connection: Mutex<Option<ConnectionSnapshot>>,
    pending_settings: Mutex<Settings>,
    history: Mutex<HistoryCache>,
    pub jobs: Mutex<HashMap<String, CancellationToken>>,
    pub quitting: AtomicBool,
    pub connection_lock: tokio::sync::Mutex<()>,
    history_revision: AtomicU64,
    connection_suspended: AtomicBool,
    temporary_paths: Mutex<HashSet<PathBuf>>,
}

const MAX_HISTORY: usize = 100;
const HISTORY_FORMAT_VERSION: u32 = 2;

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("could not read {}: {error}", path.display())),
    };
    match serde_json::from_str(&text) {
        Ok(value) => Ok(Some(value)),
        Err(error) => Err(format!(
            "could not parse {} as JSON: {error}",
            path.display()
        )),
    }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let serialized = serde_json::to_vec_pretty(value)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&temporary)?;
        file.write_all(&serialized)?;
        file.sync_all()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&temporary, path)?;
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

fn legacy_settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("settings.json")
}

fn connection_manifest_path(data_dir: &Path) -> PathBuf {
    data_dir.join("connection-v2.json")
}

fn history_path(data_dir: &Path) -> PathBuf {
    data_dir.join("history-v2.json")
}

fn empty_history(server_url: &str, connection_revision: &str) -> HistoryCache {
    HistoryCache {
        server_url: server_url.to_string(),
        connection_revision: connection_revision.to_string(),
        entries: Vec::new(),
    }
}

impl AppState {
    pub fn new(data_dir: PathBuf) -> Self {
        let store = Arc::new(SystemCredentialStore::new(data_dir.clone()));
        Self::new_with_store(data_dir, store)
    }

    pub fn new_with_store(data_dir: PathBuf, store: Arc<dyn CredentialStore>) -> Self {
        let _ = fs::create_dir_all(&data_dir);
        let legacy_settings: Settings = read_json(&legacy_settings_path(&data_dir))
            .unwrap_or(None)
            .unwrap_or_default();
        let mut pending_settings = legacy_settings;
        let mut active = None;
        let mut suspended = false;

        if let Ok(Some(manifest)) =
            read_json::<ConnectionManifest>(&connection_manifest_path(&data_dir))
        {
            match manifest.validate() {
                Ok(()) => {
                    pending_settings = manifest.settings.clone();
                    match store.load(manifest.credential_source, manifest.credential_slot) {
                        Ok(record)
                            if record.server_url == manifest.server_url
                                && record.connection_revision == manifest.connection_revision =>
                        {
                            active = Some(ConnectionSnapshot {
                                settings: manifest.settings,
                                server_url: manifest.server_url,
                                connection_revision: manifest.connection_revision,
                                source: manifest.credential_source,
                                slot: manifest.credential_slot,
                                api_key: record.api_key,
                            });
                        }
                        Ok(_) | Err(_) => suspended = true,
                    }
                }
                Err(_) => suspended = true,
            }
        } else if read_json::<ConnectionManifest>(&connection_manifest_path(&data_dir)).is_err() {
            // A malformed or future manifest is never rewritten as a first run.
            suspended = true;
        }

        let history = active
            .as_ref()
            .and_then(|_snapshot| {
                read_json::<HistoryFile>(&history_path(&data_dir))
                    .ok()
                    .flatten()
            })
            .filter(|file| {
                file.format_version == HISTORY_FORMAT_VERSION
                    && file.server_url == active.as_ref().unwrap().server_url
                    && file.connection_revision == active.as_ref().unwrap().connection_revision
            })
            .map(|mut file| {
                let active_snapshot = active.as_ref().unwrap();
                file.entries.retain(|entry| {
                    entry.server_url.as_deref() == Some(&active_snapshot.server_url)
                        && entry.connection_revision.as_deref()
                            == Some(&active_snapshot.connection_revision)
                });
                HistoryCache {
                    server_url: file.server_url,
                    connection_revision: file.connection_revision,
                    entries: file.entries,
                }
            })
            .unwrap_or_else(|| {
                empty_history(
                    active
                        .as_ref()
                        .map(|snapshot| snapshot.server_url.as_str())
                        .unwrap_or(""),
                    active
                        .as_ref()
                        .map(|snapshot| snapshot.connection_revision.as_str())
                        .unwrap_or("none"),
                )
            });

        Self {
            data_dir,
            credential_store: store,
            connection: Mutex::new(active),
            pending_settings: Mutex::new(pending_settings),
            history: Mutex::new(history),
            jobs: Mutex::new(HashMap::new()),
            quitting: AtomicBool::new(false),
            connection_lock: tokio::sync::Mutex::new(()),
            history_revision: AtomicU64::new(0),
            connection_suspended: AtomicBool::new(suspended),
            temporary_paths: Mutex::new(HashSet::new()),
        }
    }

    pub fn settings_view(&self) -> Settings {
        self.connection
            .lock()
            .unwrap()
            .as_ref()
            .map(|snapshot| snapshot.settings.clone())
            .unwrap_or_else(|| self.pending_settings.lock().unwrap().clone())
    }

    pub fn active_snapshot(&self) -> Option<ConnectionSnapshot> {
        self.connection.lock().unwrap().clone()
    }

    pub fn connection_revision(&self) -> Option<String> {
        self.active_snapshot()
            .map(|snapshot| snapshot.connection_revision)
    }

    pub fn connection_suspended(&self) -> bool {
        self.connection_suspended.load(Ordering::SeqCst)
    }

    pub fn admit_connection(
        &self,
        expected_revision: &str,
    ) -> Result<ConnectionSnapshot, CommandError> {
        let snapshot = self.active_snapshot();
        match snapshot {
            Some(snapshot) if snapshot.connection_revision == expected_revision => Ok(snapshot),
            Some(_) => Err(CommandError::new("stale_connection")),
            None => Err(CommandError::new("unauthorized")),
        }
    }

    pub fn is_connection_current(&self, expected_revision: &str) -> bool {
        self.connection_revision()
            .is_some_and(|revision| revision == expected_revision)
    }

    pub fn save_credential(
        &self,
        source: KeySource,
        slot: u8,
        record: &StoredCredential,
    ) -> Result<(), String> {
        self.credential_store.save(source, slot, record)
    }

    pub fn read_credential(&self, source: KeySource, slot: u8) -> Result<StoredCredential, String> {
        self.credential_store.load(source, slot)
    }

    pub fn write_connection_manifest(&self, manifest: &ConnectionManifest) -> std::io::Result<()> {
        manifest
            .validate()
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        write_json(&connection_manifest_path(&self.data_dir), manifest)
    }

    /// Publishes a committed connection. A rotation clears and persists an
    /// empty cache for the new identity; preferences preserve the cache.
    pub fn publish_connection(&self, snapshot: ConnectionSnapshot, connection_changed: bool) {
        let identity = (
            snapshot.server_url.clone(),
            snapshot.connection_revision.clone(),
        );
        {
            let mut connection = self.connection.lock().unwrap();
            *connection = Some(snapshot);
        }
        self.connection_suspended.store(false, Ordering::SeqCst);
        if connection_changed {
            let mut history = self.history.lock().unwrap();
            *history = empty_history(&identity.0, &identity.1);
            self.history_revision.fetch_add(1, Ordering::SeqCst);
            self.persist_history_locked(&history);
        }
    }

    pub fn snapshot_history(&self) -> Vec<HistoryEntry> {
        self.history.lock().unwrap().entries.clone()
    }

    pub fn history_revision(&self) -> u64 {
        self.history_revision.load(Ordering::SeqCst)
    }

    pub fn contains_current_entries(&self, ids: &[String], revision: &str) -> bool {
        if !self.is_connection_current(revision) {
            return false;
        }
        let history = self.history.lock().unwrap();
        ids.iter().all(|id| {
            history.entries.iter().any(|entry| {
                entry.id == *id
                    && entry.connection_revision.as_deref() == Some(revision)
                    && history.connection_revision == revision
            })
        })
    }

    pub fn add_history_if_current(&self, mut entry: HistoryEntry, revision: &str) -> bool {
        if !self.is_connection_current(revision) {
            return false;
        }
        let mut history = self.history.lock().unwrap();
        if history.connection_revision != revision
            || entry.server_url.as_deref() != Some(&history.server_url)
        {
            return false;
        }
        entry.connection_revision = Some(revision.to_string());
        self.history_revision.fetch_add(1, Ordering::SeqCst);
        history.entries.retain(|existing| existing.id != entry.id);
        history.entries.insert(0, entry);
        history.entries.truncate(MAX_HISTORY);
        self.persist_history_locked(&history);
        true
    }

    pub fn replace_history_if_current(
        &self,
        entries: Vec<HistoryEntry>,
        history_revision: u64,
        connection_revision: &str,
    ) -> bool {
        let active_server = self
            .connection_revision()
            .filter(|revision| revision == connection_revision)
            .and_then(|_| self.active_snapshot().map(|snapshot| snapshot.server_url));
        let Some(active_server) = active_server else {
            return false;
        };
        let mut history = self.history.lock().unwrap();
        if history.connection_revision != connection_revision
            || self.history_revision() != history_revision
        {
            return false;
        }
        let mut marked = entries;
        for entry in &mut marked {
            entry.connection_revision = Some(connection_revision.to_string());
        }
        *history = HistoryCache {
            server_url: active_server,
            connection_revision: connection_revision.to_string(),
            entries: marked,
        };
        self.history_revision.fetch_add(1, Ordering::SeqCst);
        self.persist_history_locked(&history);
        true
    }

    pub fn remove_history_if_current(
        &self,
        ids: &[String],
        revision: &str,
    ) -> Option<Vec<HistoryEntry>> {
        if !self.is_connection_current(revision) {
            return None;
        }
        let mut history = self.history.lock().unwrap();
        if history.connection_revision != revision {
            return None;
        }
        self.history_revision.fetch_add(1, Ordering::SeqCst);
        let cache_revision = history.connection_revision.clone();
        history.entries.retain(|entry| {
            !ids.iter().any(|id| {
                id == &entry.id
                    && entry.connection_revision.as_deref() == Some(revision)
                    && cache_revision == revision
            })
        });
        self.persist_history_locked(&history);
        Some(history.entries.clone())
    }

    pub fn register_temporary(&self, path: PathBuf) {
        self.temporary_paths.lock().unwrap().insert(path);
    }

    pub fn take_temporary(&self, path: &Path) -> bool {
        self.temporary_paths.lock().unwrap().remove(path)
    }

    fn persist_history_locked(&self, history: &HistoryCache) {
        let file = HistoryFile {
            format_version: HISTORY_FORMAT_VERSION,
            server_url: history.server_url.clone(),
            connection_revision: history.connection_revision.clone(),
            entries: history.entries.clone(),
        };
        if let Err(error) = write_json(&history_path(&self.data_dir), &file) {
            eprintln!("could not persist history: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::MemoryCredentialStore;

    fn entry(id: &str, revision: &str) -> HistoryEntry {
        HistoryEntry {
            id: id.to_string(),
            name: format!("{id}.txt"),
            url: format!("https://files.example.com/d?id={id}"),
            time: "2026-11-28T10:00:00Z".to_string(),
            downloads: 0,
            last_download: None,
            expires_at: None,
            server_url: Some("https://files.example.com/".to_string()),
            connection_revision: Some(revision.to_string()),
        }
    }

    fn manifest(
        revision: &str,
        source: KeySource,
        slot: u8,
    ) -> (ConnectionManifest, StoredCredential) {
        let settings = Settings {
            server_url: "https://files.example.com/".to_string(),
            ..Settings::default()
        };
        (
            ConnectionManifest {
                format_version: 2,
                settings: settings.clone(),
                server_url: settings.server_url.clone(),
                connection_revision: revision.to_string(),
                credential_source: source,
                credential_slot: slot,
            },
            StoredCredential {
                api_key: "test-key".to_string(),
                server_url: settings.server_url,
                connection_revision: revision.to_string(),
            },
        )
    }

    #[test]
    fn migration_never_activates_the_legacy_global_credential() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-state-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        let legacy = Settings {
            server_url: "https://files.example.com/".to_string(),
            days: 9,
            ..Settings::default()
        };
        write_json(&legacy_settings_path(&directory), &legacy).unwrap();

        let state =
            AppState::new_with_store(directory.clone(), Arc::new(MemoryCredentialStore::new()));
        assert!(state.active_snapshot().is_none());
        assert!(!state.connection_suspended());
        assert_eq!(state.settings_view().days, 9);
        assert!(state.snapshot_history().is_empty());

        // The migration must remain conservative across repeated starts: the
        // legacy key association is never inferred and the legacy files stay
        // untouched until the user confirms a V2 connection.
        let reopened =
            AppState::new_with_store(directory.clone(), Arc::new(MemoryCredentialStore::new()));
        assert!(reopened.active_snapshot().is_none());
        assert!(!reopened.connection_suspended());
        assert_eq!(reopened.settings_view().days, 9);
        assert!(fs::read_to_string(legacy_settings_path(&directory)).is_ok());

        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn suspends_when_the_manifest_record_is_missing() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-state-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        let (manifest, record) = manifest("revision-a", KeySource::File, 1);
        write_json(&connection_manifest_path(&directory), &manifest).unwrap();
        let store = MemoryCredentialStore::new();
        store.save(KeySource::File, 0, &record).unwrap();

        let state = AppState::new_with_store(directory.clone(), Arc::new(store));
        assert!(state.active_snapshot().is_none());
        assert!(state.connection_suspended());

        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn accepts_only_the_record_and_history_of_the_active_identity() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-state-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        let (manifest, record) = manifest("revision-a", KeySource::File, 1);
        write_json(&connection_manifest_path(&directory), &manifest).unwrap();
        let store = MemoryCredentialStore::new();
        store.save(KeySource::File, 1, &record).unwrap();
        write_json(
            &history_path(&directory),
            &HistoryFile {
                format_version: HISTORY_FORMAT_VERSION,
                server_url: "https://files.example.com/".to_string(),
                connection_revision: "revision-a".to_string(),
                entries: vec![
                    entry("one", "revision-a"),
                    HistoryEntry {
                        server_url: Some("https://other.example.com/".to_string()),
                        ..entry("wrong-server", "revision-a")
                    },
                    HistoryEntry {
                        connection_revision: Some("revision-old".to_string()),
                        ..entry("wrong-revision", "revision-a")
                    },
                ],
            },
        )
        .unwrap();

        let state = AppState::new_with_store(directory.clone(), Arc::new(store));
        assert!(state.active_snapshot().is_some());
        assert_eq!(state.snapshot_history().len(), 1);
        assert_eq!(state.snapshot_history()[0].id, "one");
        assert!(state.contains_current_entries(&["one".to_string()], "revision-a"));
        assert!(!state.contains_current_entries(&["one".to_string()], "revision-b"));
        assert!(!state.add_history_if_current(entry("late", "revision-a"), "revision-b"));
        assert!(state
            .remove_history_if_current(&["one".to_string()], "revision-b")
            .is_none());

        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn a_committed_connection_survives_reopening_the_state() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-state-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        let store: Arc<dyn CredentialStore> = Arc::new(MemoryCredentialStore::new());
        let snapshot = ConnectionSnapshot {
            settings: Settings {
                server_url: "https://files.example.com/".to_string(),
                days: 7,
                ..Settings::default()
            },
            server_url: "https://files.example.com/".to_string(),
            connection_revision: "revision-b".to_string(),
            source: KeySource::File,
            slot: 1,
            api_key: "new-key".to_string(),
        };
        let record = StoredCredential {
            api_key: snapshot.api_key.clone(),
            server_url: snapshot.server_url.clone(),
            connection_revision: snapshot.connection_revision.clone(),
        };
        store.save(KeySource::File, 1, &record).unwrap();
        let state = AppState::new_with_store(directory.clone(), Arc::clone(&store));
        state
            .write_connection_manifest(&ConnectionManifest::from_snapshot(&snapshot))
            .unwrap();
        state.publish_connection(snapshot, true);

        let reopened = AppState::new_with_store(directory.clone(), Arc::clone(&store));
        let active = reopened.active_snapshot().unwrap();
        assert_eq!(active.connection_revision, "revision-b");
        assert_eq!(active.settings.days, 7);
        assert!(reopened.snapshot_history().is_empty());
        assert!(
            read_json::<HistoryFile>(&history_path(&directory))
                .unwrap()
                .unwrap()
                .connection_revision
                == "revision-b"
        );

        let _ = fs::remove_dir_all(directory);
    }
}
