use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub server_url: String,
    pub days: i64,
    pub downloads: i64,
    pub language: String,
    #[serde(default = "default_refresh_seconds")]
    pub refresh_seconds: u32,
    #[serde(default)]
    pub connection_revision: u64,
    #[serde(default)]
    pub history_schema: u64,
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
            connection_revision: 0,
            history_schema: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
    pub connection_revision: Option<u64>,
}

pub struct AppState {
    pub data_dir: PathBuf,
    pub settings: Mutex<Settings>,
    pub history: Mutex<Vec<HistoryEntry>>,
    pub jobs: Mutex<HashMap<String, CancellationToken>>,
    pub quitting: AtomicBool,
    pub connection_lock: tokio::sync::Mutex<()>,
    history_revision: AtomicU64,
    connection_revision: AtomicU64,
    temporary_paths: Mutex<HashSet<PathBuf>>,
}

const MAX_HISTORY: usize = 100;

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            eprintln!("could not read {}: {error}", path.display());
            return None;
        }
    };
    match serde_json::from_str(&text) {
        Ok(value) => Some(value),
        Err(error) => {
            eprintln!(
                "could not parse {} as JSON; using defaults: {error}",
                path.display()
            );
            None
        }
    }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let serialized = serde_json::to_vec_pretty(value)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, serialized)?;
    fs::rename(&temporary, path)
}

fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("settings.json")
}

fn history_path(data_dir: &Path) -> PathBuf {
    data_dir.join("history.json")
}

impl AppState {
    pub fn new(data_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&data_dir);
        let mut settings: Settings = read_json(&settings_path(&data_dir)).unwrap_or_default();
        let mut history =
            read_json::<Vec<HistoryEntry>>(&history_path(&data_dir)).unwrap_or_default();
        if settings.history_schema < 1 {
            // Drop caches written before server/generation identities existed.
            settings.history_schema = 1;
            let _ = write_json(&settings_path(&data_dir), &settings);
            history.clear();
        }
        let current_server = settings.server_url.trim_end_matches('/');
        let current_revision = settings.connection_revision;
        history.retain(|entry| {
            entry
                .server_url
                .as_deref()
                .map(|server| server.trim_end_matches('/') == current_server)
                .unwrap_or(false)
                && entry.connection_revision == Some(current_revision)
        });
        Self {
            data_dir,
            settings: Mutex::new(settings),
            history: Mutex::new(history),
            jobs: Mutex::new(HashMap::new()),
            quitting: AtomicBool::new(false),
            connection_lock: tokio::sync::Mutex::new(()),
            history_revision: AtomicU64::new(0),
            connection_revision: AtomicU64::new(current_revision),
            temporary_paths: Mutex::new(HashSet::new()),
        }
    }

    pub fn save_settings(&self) -> std::io::Result<()> {
        let settings = self.settings.lock().unwrap().clone();
        write_json(&settings_path(&self.data_dir), &settings)
    }

    pub fn snapshot_settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    pub fn snapshot_history(&self) -> Vec<HistoryEntry> {
        self.history.lock().unwrap().clone()
    }

    pub fn connection_revision(&self) -> u64 {
        self.connection_revision.load(Ordering::SeqCst)
    }

    /// Invalidates all in-flight operations and clears the cache when the
    /// server URL or the API key changes.
    pub fn activate_connection(&self, revision: u64) {
        self.connection_revision.store(revision, Ordering::SeqCst);
        self.clear_history();
    }

    pub fn clear_history(&self) {
        let mut history = self.history.lock().unwrap();
        self.history_revision.fetch_add(1, Ordering::SeqCst);
        history.clear();
        if let Err(error) = write_json(&history_path(&self.data_dir), &*history) {
            eprintln!("could not persist history: {error}");
        }
    }

    pub fn contains_current_entries(
        &self,
        ids: &[String],
        revision: u64,
        server_url: &str,
    ) -> bool {
        let history = self.history.lock().unwrap();
        if self.connection_revision() != revision {
            return false;
        }
        ids.iter().all(|id| {
            history.iter().any(|entry| {
                entry.id == *id
                    && entry.connection_revision == Some(revision)
                    && entry.server_url.as_deref() == Some(server_url)
            })
        })
    }

    pub fn register_temporary(&self, path: PathBuf) {
        self.temporary_paths.lock().unwrap().insert(path);
    }

    pub fn take_temporary(&self, path: &Path) -> bool {
        self.temporary_paths.lock().unwrap().remove(path)
    }

    pub fn add_history_if_current(
        &self,
        entry: HistoryEntry,
        revision: u64,
        server_url: &str,
    ) -> bool {
        let mut history = self.history.lock().unwrap();
        if self.connection_revision() != revision
            || entry.server_url.as_deref() != Some(server_url)
            || entry.connection_revision != Some(revision)
        {
            return false;
        }
        self.history_revision.fetch_add(1, Ordering::SeqCst);
        history.retain(|existing| existing.id != entry.id);
        history.insert(0, entry);
        history.truncate(MAX_HISTORY);
        if let Err(error) = write_json(&history_path(&self.data_dir), &*history) {
            eprintln!("could not persist history: {error}");
        }
        true
    }

    pub fn history_revision(&self) -> u64 {
        self.history_revision.load(Ordering::SeqCst)
    }

    /// Replaces the cache only if neither the history nor the connection
    /// changed while the HTTP request was in flight.
    pub fn replace_history_if_unchanged(
        &self,
        entries: Vec<HistoryEntry>,
        history_revision: u64,
        connection_revision: u64,
    ) -> bool {
        let mut history = self.history.lock().unwrap();
        if self.history_revision() != history_revision
            || self.connection_revision() != connection_revision
        {
            return false;
        }
        *history = entries;
        self.history_revision.fetch_add(1, Ordering::SeqCst);
        if let Err(error) = write_json(&history_path(&self.data_dir), &*history) {
            eprintln!("could not persist history: {error}");
        }
        true
    }

    /// Removes entries only if they still belong to the same connection
    /// generation and server. Returns `None` if the connection changed.
    pub fn remove_history_if_current(
        &self,
        ids: &[String],
        revision: u64,
        server_url: &str,
    ) -> Option<Vec<HistoryEntry>> {
        let mut history = self.history.lock().unwrap();
        if self.connection_revision() != revision {
            return None;
        }
        self.history_revision.fetch_add(1, Ordering::SeqCst);
        history.retain(|entry| {
            !ids.iter().any(|id| {
                id == &entry.id
                    && entry.connection_revision == Some(revision)
                    && entry.server_url.as_deref() == Some(server_url)
            })
        });
        if let Err(error) = write_json(&history_path(&self.data_dir), &*history) {
            eprintln!("could not persist history: {error}");
        }
        Some(history.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> HistoryEntry {
        HistoryEntry {
            id: id.to_string(),
            name: format!("{id}.txt"),
            url: format!("https://files.example.com/d?id={id}"),
            time: "2026-11-28T10:00:00Z".to_string(),
            downloads: 0,
            last_download: None,
            expires_at: None,
            server_url: Some("https://files.example.com/".to_string()),
            connection_revision: Some(0),
        }
    }

    #[test]
    fn discards_a_sync_snapshot_after_a_mutation() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-state-test-{}", uuid::Uuid::new_v4()));
        let state = AppState::new(directory.clone());
        let history_revision = state.history_revision();
        let connection_revision = state.connection_revision();
        let server = "https://files.example.com/";

        assert!(state.add_history_if_current(entry("new"), connection_revision, server));
        assert!(state.history_revision() > history_revision);
        assert!(!state.replace_history_if_unchanged(
            vec![entry("stale")],
            history_revision,
            connection_revision
        ));
        assert_eq!(state.snapshot_history()[0].id, "new");

        let current = state.history_revision();
        assert!(state.replace_history_if_unchanged(
            vec![entry("synced")],
            current,
            connection_revision
        ));
        assert_eq!(state.snapshot_history()[0].id, "synced");

        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn rejects_operations_from_a_previous_connection() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-state-test-{}", uuid::Uuid::new_v4()));
        let state = AppState::new(directory.clone());
        let server = "https://files.example.com/";
        let old_revision = state.connection_revision();
        assert!(state.add_history_if_current(entry("old"), old_revision, server));
        assert!(state.contains_current_entries(&["old".to_string()], old_revision, server));

        state.activate_connection(old_revision + 1);
        assert!(state.snapshot_history().is_empty());
        assert_eq!(state.connection_revision(), old_revision + 1);
        assert!(!state.contains_current_entries(&["old".to_string()], old_revision, server));
        assert!(!state.add_history_if_current(entry("late"), old_revision, server));
        assert!(state
            .remove_history_if_current(&["old".to_string()], old_revision, server)
            .is_none());

        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn drops_legacy_or_other_server_entries_on_startup() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-state-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        let settings = Settings {
            server_url: "https://files.example.com/".to_string(),
            connection_revision: 9,
            history_schema: 1,
            ..Settings::default()
        };
        write_json(&settings_path(&directory), &settings).unwrap();
        write_json(
            &history_path(&directory),
            &vec![
                HistoryEntry {
                    server_url: Some("https://files.example.com/".to_string()),
                    connection_revision: Some(9),
                    ..entry("current")
                },
                HistoryEntry {
                    server_url: Some("https://other.example.com/".to_string()),
                    connection_revision: Some(9),
                    ..entry("other")
                },
                HistoryEntry {
                    server_url: None,
                    connection_revision: None,
                    ..entry("legacy")
                },
            ],
        )
        .unwrap();

        let state = AppState::new(directory.clone());
        let history = state.snapshot_history();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].id, "current");
        assert_eq!(history[0].connection_revision, Some(9));

        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn drops_pre_identity_cache_once() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-state-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        let settings = Settings {
            server_url: "https://files.example.com/".to_string(),
            history_schema: 0,
            ..Settings::default()
        };
        write_json(&settings_path(&directory), &settings).unwrap();
        write_json(&history_path(&directory), &vec![entry("legacy")]).unwrap();

        let state = AppState::new(directory.clone());
        assert!(state.snapshot_history().is_empty());
        let migrated: Settings = read_json(&settings_path(&directory)).unwrap();
        assert_eq!(migrated.history_schema, 1);

        let _ = fs::remove_dir_all(directory);
    }
}
