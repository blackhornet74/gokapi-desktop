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
}

pub struct AppState {
    pub data_dir: PathBuf,
    pub settings: Mutex<Settings>,
    pub history: Mutex<Vec<HistoryEntry>>,
    pub jobs: Mutex<HashMap<String, CancellationToken>>,
    pub quitting: AtomicBool,
    history_revision: AtomicU64,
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
        let settings = read_json(&settings_path(&data_dir)).unwrap_or_default();
        let history = read_json::<Vec<HistoryEntry>>(&history_path(&data_dir)).unwrap_or_default();
        Self {
            data_dir,
            settings: Mutex::new(settings),
            history: Mutex::new(history),
            jobs: Mutex::new(HashMap::new()),
            quitting: AtomicBool::new(false),
            history_revision: AtomicU64::new(0),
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

    pub fn clear_history(&self) {
        let mut history = self.history.lock().unwrap();
        self.history_revision.fetch_add(1, Ordering::SeqCst);
        history.clear();
        if let Err(error) = write_json(&history_path(&self.data_dir), &*history) {
            eprintln!("could not persist history: {error}");
        }
    }

    pub fn register_temporary(&self, path: PathBuf) {
        self.temporary_paths.lock().unwrap().insert(path);
    }

    pub fn take_temporary(&self, path: &Path) -> bool {
        self.temporary_paths.lock().unwrap().remove(path)
    }

    pub fn add_history(&self, entry: HistoryEntry) {
        let mut history = self.history.lock().unwrap();
        self.history_revision.fetch_add(1, Ordering::SeqCst);
        history.retain(|existing| existing.id != entry.id);
        history.insert(0, entry);
        history.truncate(MAX_HISTORY);
        if let Err(error) = write_json(&history_path(&self.data_dir), &*history) {
            eprintln!("could not persist history: {error}");
        }
    }

    pub fn history_revision(&self) -> u64 {
        self.history_revision.load(Ordering::SeqCst)
    }

    /// Replaces the cache only if no upload/delete/sync changed it while the
    /// HTTP request was in flight. Returns whether the snapshot was applied.
    pub fn replace_history_if_unchanged(&self, entries: Vec<HistoryEntry>, revision: u64) -> bool {
        let mut history = self.history.lock().unwrap();
        if self.history_revision() != revision {
            return false;
        }
        *history = entries;
        self.history_revision.fetch_add(1, Ordering::SeqCst);
        if let Err(error) = write_json(&history_path(&self.data_dir), &*history) {
            eprintln!("could not persist history: {error}");
        }
        true
    }

    pub fn remove_history(&self, ids: &[String]) -> Vec<HistoryEntry> {
        let mut history = self.history.lock().unwrap();
        self.history_revision.fetch_add(1, Ordering::SeqCst);
        history.retain(|entry| !ids.iter().any(|id| id == &entry.id));
        if let Err(error) = write_json(&history_path(&self.data_dir), &*history) {
            eprintln!("could not persist history: {error}");
        }
        history.clone()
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
            server_url: None,
        }
    }

    #[test]
    fn discards_a_sync_snapshot_after_a_mutation() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-state-test-{}", uuid::Uuid::new_v4()));
        let state = AppState::new(directory.clone());
        let revision = state.history_revision();

        state.add_history(entry("new"));
        assert!(state.history_revision() > revision);
        assert!(!state.replace_history_if_unchanged(vec![entry("stale")], revision));
        assert_eq!(state.snapshot_history()[0].id, "new");

        let current = state.history_revision();
        assert!(state.replace_history_if_unchanged(vec![entry("synced")], current));
        assert_eq!(state.snapshot_history()[0].id, "synced");

        let _ = fs::remove_dir_all(directory);
    }
}
