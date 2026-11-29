use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::atomic_file::{sync_parent, PreparedFile};
use crate::credentials::{
    CredentialStore, KeySource, StoredCredential, SystemCredentialStore, SLOT_COUNT,
};
use crate::error::CommandError;
use crate::gokapi;

#[cfg(test)]
#[path = "state_tests.rs"]
pub(crate) mod tests;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
pub struct ConnectionIdentity {
    pub server_url: String,
    pub connection_revision: String,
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
    #[serde(flatten)]
    pub identity: ConnectionIdentity,
}

pub struct ConnectionSnapshot {
    pub identity: ConnectionIdentity,
    pub api_key: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionManifest {
    format_version: u32,
    settings: Settings,
    #[serde(flatten)]
    identity: ConnectionIdentity,
    credential_source: KeySource,
    credential_slot: u8,
}

impl ConnectionManifest {
    fn valid(&self) -> bool {
        self.format_version == 2
            && self.credential_slot < SLOT_COUNT
            && uuid::Uuid::parse_str(&self.identity.connection_revision).is_ok()
            && self.settings.server_url == self.identity.server_url
            && gokapi::normalize_server(&self.identity.server_url)
                .is_ok_and(|url| url.as_str() == self.identity.server_url)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryFile {
    format_version: u32,
    #[serde(flatten)]
    identity: ConnectionIdentity,
    entries: Vec<HistoryEntry>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionView {
    pub settings: Settings,
    pub key_present: bool,
    pub key_source: Option<&'static str>,
    pub history: Vec<HistoryEntry>,
    pub connection_revision: Option<String>,
    pub connection_suspended: bool,
    pub connection_blocked: bool,
    pub history_durable: bool,
    pub history_revision: u64,
}

pub struct HistorySnapshot {
    pub entries: Vec<HistoryEntry>,
    pub durable: bool,
    pub revision: u64,
}

enum ManifestState {
    Missing,
    Known(Box<ConnectionManifest>),
    Blocked,
}

struct Recovery {
    previous: Option<ConnectionManifest>,
    candidate: ConnectionManifest,
}

struct ActiveState {
    manifest: ManifestState,
    snapshot: Option<Arc<ConnectionSnapshot>>,
    history: Vec<HistoryEntry>,
    history_revision: u64,
    history_durable: bool,
    recovery: Option<Recovery>,
}

impl ActiveState {
    fn current(&self, identity: &ConnectionIdentity) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|snapshot| &snapshot.identity == identity)
    }
}

pub struct AppState {
    pub data_dir: PathBuf,
    credential_store: Arc<dyn CredentialStore>,
    legacy_settings: Settings,
    active: Mutex<ActiveState>,
    writers: Mutex<()>,
    pub jobs: Mutex<HashMap<String, CancellationToken>>,
    pub quitting: AtomicBool,
    temporary_paths: Mutex<HashSet<PathBuf>>,
}

const MAX_HISTORY: usize = 100;

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> io::Result<Option<T>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(io::Error::other)
}

fn read_manifest(path: &Path) -> ManifestState {
    match read_json::<ConnectionManifest>(path) {
        Ok(None) => ManifestState::Missing,
        Ok(Some(manifest)) if manifest.valid() => ManifestState::Known(Box::new(manifest)),
        // Preserve any file whose format or slot ownership cannot be determined.
        _ => ManifestState::Blocked,
    }
}

fn load_snapshot(
    store: &dyn CredentialStore,
    manifest: &ConnectionManifest,
) -> Option<Arc<ConnectionSnapshot>> {
    let record = store
        .load(manifest.credential_source, manifest.credential_slot)
        .ok()?;
    if record.server_url != manifest.identity.server_url
        || record.connection_revision != manifest.identity.connection_revision
        || record.api_key.trim().is_empty()
    {
        return None;
    }
    Some(Arc::new(ConnectionSnapshot {
        identity: manifest.identity.clone(),
        api_key: record.api_key,
    }))
}

fn load_history(path: &Path, snapshot: Option<&ConnectionSnapshot>) -> Option<Vec<HistoryEntry>> {
    let identity = &snapshot?.identity;
    let file = read_json::<HistoryFile>(path).ok()??;
    if file.format_version != 2 || &file.identity != identity {
        return None;
    }
    let mut ids = HashSet::new();
    if file
        .entries
        .iter()
        .any(|entry| &entry.identity != identity || entry.id.is_empty() || !ids.insert(&entry.id))
    {
        return None;
    }
    Some(file.entries)
}

impl AppState {
    pub fn new(data_dir: PathBuf) -> Self {
        Self::new_with_store(
            data_dir.clone(),
            Arc::new(SystemCredentialStore::new(data_dir)),
        )
    }

    pub(crate) fn new_with_store(
        data_dir: PathBuf,
        credential_store: Arc<dyn CredentialStore>,
    ) -> Self {
        let legacy_settings = read_json(&data_dir.join("settings.json"))
            .ok()
            .flatten()
            .unwrap_or_default();
        let manifest_path = data_dir.join("connection-v2.json");
        let manifest = read_manifest(&manifest_path);
        let snapshot = match &manifest {
            ManifestState::Known(manifest) if sync_parent(&manifest_path).is_ok() => {
                load_snapshot(credential_store.as_ref(), manifest)
            }
            _ => None,
        };
        let history = load_history(&data_dir.join("history-v2.json"), snapshot.as_deref());
        Self {
            data_dir,
            credential_store,
            legacy_settings,
            active: Mutex::new(ActiveState {
                manifest,
                snapshot,
                history_durable: history.is_some(),
                history: history.unwrap_or_default(),
                history_revision: 0,
                recovery: None,
            }),
            writers: Mutex::new(()),
            jobs: Mutex::new(HashMap::new()),
            quitting: AtomicBool::new(false),
            temporary_paths: Mutex::new(HashSet::new()),
        }
    }

    fn manifest_path(&self) -> PathBuf {
        self.data_dir.join("connection-v2.json")
    }

    fn history_path(&self) -> PathBuf {
        self.data_dir.join("history-v2.json")
    }

    fn view_locked(&self, state: &ActiveState) -> ConnectionView {
        let manifest = match &state.manifest {
            ManifestState::Known(manifest) => Some(manifest.as_ref()),
            _ => None,
        };
        let key_present = state.snapshot.is_some();
        ConnectionView {
            settings: manifest.map_or_else(
                || self.legacy_settings.clone(),
                |manifest| manifest.settings.clone(),
            ),
            key_present,
            key_source: manifest
                .filter(|_| key_present)
                .map(|manifest| manifest.credential_source.as_str()),
            history: state.history.clone(),
            connection_revision: state
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.identity.connection_revision.clone()),
            connection_suspended: !key_present
                && (!matches!(state.manifest, ManifestState::Missing) || state.recovery.is_some()),
            connection_blocked: matches!(state.manifest, ManifestState::Blocked)
                || state.recovery.is_some(),
            history_durable: state.history_durable,
            history_revision: state.history_revision,
        }
    }

    pub fn view(&self) -> ConnectionView {
        self.view_locked(&self.active.lock().unwrap())
    }

    pub fn bootstrap(&self) -> (ConnectionView, bool) {
        let view = self.view();
        if view.connection_suspended {
            let recovered = self.retry_connection();
            let retry_cleanup = recovered.key_present;
            return (recovered, retry_cleanup);
        }
        (view, false)
    }

    fn retry_connection(&self) -> ConnectionView {
        let _writer = self.writers.lock().unwrap();
        let disk = read_manifest(&self.manifest_path());
        let can_load = {
            let state = self.active.lock().unwrap();
            if state.snapshot.is_some() {
                return self.view_locked(&state);
            }
            state.recovery.as_ref().is_none_or(|recovery| match &disk {
                ManifestState::Missing => recovery.previous.is_none(),
                ManifestState::Known(manifest) => {
                    **manifest == recovery.candidate || recovery.previous.as_ref() == Some(manifest)
                }
                ManifestState::Blocked => false,
            })
        };
        if !can_load || sync_parent(&self.manifest_path()).is_err() {
            return self.view();
        }
        let snapshot = match &disk {
            ManifestState::Known(manifest) => {
                load_snapshot(self.credential_store.as_ref(), manifest)
            }
            _ => None,
        };
        let history = load_history(&self.history_path(), snapshot.as_deref());
        let mut state = self.active.lock().unwrap();
        if state.recovery.is_some() && snapshot.is_none() && !matches!(disk, ManifestState::Missing)
        {
            return self.view_locked(&state);
        }
        state.recovery = None;
        state.manifest = disk;
        state.snapshot = snapshot;
        state.history_durable = history.is_some();
        state.history = history.unwrap_or_default();
        state.history_revision += 1;
        self.view_locked(&state)
    }

    pub fn save_connection(
        &self,
        settings: Settings,
        key: &str,
        allow_fallback: bool,
        expected: Option<&ConnectionIdentity>,
    ) -> Result<(ConnectionView, bool), CommandError> {
        self.save_with(
            settings,
            key,
            allow_fallback,
            expected,
            PreparedFile::replace,
        )
    }

    fn save_with(
        &self,
        settings: Settings,
        key: &str,
        allow_fallback: bool,
        expected: Option<&ConnectionIdentity>,
        replace: impl FnOnce(PreparedFile) -> io::Result<()>,
    ) -> Result<(ConnectionView, bool), CommandError> {
        let _writer = self.writers.lock().unwrap();
        let (previous, active) = {
            let state = self.active.lock().unwrap();
            if state.recovery.is_some() || matches!(state.manifest, ManifestState::Blocked) {
                return Err(CommandError::new("connection_blocked"));
            }
            if state.snapshot.as_ref().map(|s| &s.identity) != expected {
                return Err(CommandError::new("stale_connection"));
            }
            let previous = match &state.manifest {
                ManifestState::Known(manifest) => Some(manifest.as_ref().clone()),
                _ => None,
            };
            (previous, state.snapshot.clone())
        };
        let changed = active
            .as_ref()
            .is_none_or(|snapshot| snapshot.identity.server_url != settings.server_url)
            || !key.is_empty();
        if changed && key.is_empty() {
            return Err(CommandError::new("key_required"));
        }
        let (candidate, snapshot) = if changed {
            let identity = ConnectionIdentity {
                server_url: settings.server_url.clone(),
                connection_revision: uuid::Uuid::new_v4().to_string(),
            };
            let slot = previous
                .as_ref()
                .map_or(0, |manifest| 1 - manifest.credential_slot);
            let record = StoredCredential {
                server_url: identity.server_url.clone(),
                connection_revision: identity.connection_revision.clone(),
                api_key: key.to_string(),
            };
            let credential_source = self.stage_credential(slot, &record, allow_fallback)?;
            let candidate = ConnectionManifest {
                format_version: 2,
                settings,
                identity: identity.clone(),
                credential_source,
                credential_slot: slot,
            };
            (
                candidate,
                Arc::new(ConnectionSnapshot {
                    identity,
                    api_key: record.api_key,
                }),
            )
        } else {
            let mut candidate = previous.as_ref().unwrap().clone();
            candidate.settings = settings;
            (candidate, active.unwrap())
        };

        let path = self.manifest_path();
        let prepared = PreparedFile::json(&path, &candidate)
            .map_err(|error| CommandError::io(error.to_string()))?;
        let mut state = self.active.lock().unwrap();
        if let Err(error) = replace(prepared) {
            let disk = read_manifest(&path);
            let previous_intact = match &disk {
                ManifestState::Missing => previous.is_none(),
                ManifestState::Known(manifest) => previous.as_ref() == Some(manifest),
                ManifestState::Blocked => false,
            };
            if previous_intact {
                return Err(CommandError::io(error.to_string()));
            }
            state.recovery = Some(Recovery {
                previous,
                candidate,
            });
            state.snapshot = None;
            state.history.clear();
            state.history_durable = false;
            state.history_revision += 1;
            return Err(CommandError::new("connection_uncertain"));
        }
        state.manifest = ManifestState::Known(Box::new(candidate));
        state.snapshot = Some(snapshot);
        if changed {
            state.history.clear();
            state.history_revision += 1;
            self.persist_history(&mut state);
        }
        Ok((self.view_locked(&state), changed))
    }

    fn stage_credential(
        &self,
        slot: u8,
        record: &StoredCredential,
        allow_fallback: bool,
    ) -> Result<KeySource, CommandError> {
        let try_source = |source| -> Result<(), String> {
            self.credential_store.save(source, slot, record)?;
            if self.credential_store.load(source, slot)? != *record {
                return Err("credential record verification failed".into());
            }
            Ok(())
        };
        if allow_fallback {
            // This retry has explicit consent after a keyring failure.
            try_source(KeySource::File).map_err(CommandError::io)?;
            return Ok(KeySource::File);
        }
        try_source(KeySource::Keyring)
            .map_err(|error| CommandError::with_detail("keyring_unavailable", error))?;
        Ok(KeySource::Keyring)
    }

    fn cleanup_slots(&self, manifest: &ConnectionManifest) {
        for source in [KeySource::File, KeySource::Keyring] {
            for slot in 0..SLOT_COUNT {
                if (source, slot) == (manifest.credential_source, manifest.credential_slot) {
                    continue;
                }
                if self.credential_store.remove(source, slot).is_err() {
                    eprintln!("could not remove inactive {} credential slot {slot}; will retry on the next save or recovery", source.as_str());
                }
            }
        }
    }

    pub fn cleanup_current(&self) {
        let _writer = self.writers.lock().unwrap();
        let state = self.active.lock().unwrap();
        let ManifestState::Known(manifest) = &state.manifest else {
            return;
        };
        if state.snapshot.is_none() {
            return;
        }
        let manifest = manifest.as_ref().clone();
        drop(state);
        if sync_parent(&self.manifest_path()).is_ok() {
            self.cleanup_slots(&manifest);
        }
    }

    /// Atomically admits the complete connection and, for deletes, verifies
    /// that every ID belongs to the durable cache of that same connection.
    pub fn admit(
        &self,
        expected: &ConnectionIdentity,
        delete_ids: Option<&[String]>,
    ) -> Result<(Arc<ConnectionSnapshot>, u64), CommandError> {
        let state = self.active.lock().unwrap();
        let snapshot = state
            .snapshot
            .as_ref()
            .ok_or_else(|| CommandError::new("unauthorized"))?;
        if &snapshot.identity != expected {
            return Err(CommandError::new("stale_connection"));
        }
        if let Some(ids) = delete_ids {
            if !state.history_durable {
                return Err(CommandError::new("history_unavailable"));
            }
            if !ids
                .iter()
                .all(|id| state.history.iter().any(|entry| &entry.id == id))
            {
                return Err(CommandError::new("stale_profile"));
            }
        }
        Ok((Arc::clone(snapshot), state.history_revision))
    }

    pub fn is_current(&self, identity: &ConnectionIdentity) -> bool {
        self.active.lock().unwrap().current(identity)
    }

    pub fn add_history(&self, entry: HistoryEntry) -> Option<HistorySnapshot> {
        let mut state = self.active.lock().unwrap();
        if !state.current(&entry.identity) {
            return None;
        }
        state.history.retain(|row| row.id != entry.id);
        state.history.insert(0, entry);
        state.history.truncate(MAX_HISTORY);
        self.finish_history(&mut state);
        Some(Self::history_snapshot(&state))
    }

    pub fn replace_history(
        &self,
        identity: &ConnectionIdentity,
        revision: u64,
        entries: Vec<HistoryEntry>,
    ) -> Option<HistorySnapshot> {
        let mut state = self.active.lock().unwrap();
        if !state.current(identity)
            || state.history_revision != revision
            || entries.iter().any(|entry| &entry.identity != identity)
        {
            return None;
        }
        let mut ids = HashSet::new();
        state.history = entries
            .into_iter()
            .filter(|entry| !entry.id.is_empty() && ids.insert(entry.id.clone()))
            .collect();
        self.finish_history(&mut state);
        Some(Self::history_snapshot(&state))
    }

    pub fn remove_history(
        &self,
        identity: &ConnectionIdentity,
        ids: &[String],
    ) -> Option<HistorySnapshot> {
        let mut state = self.active.lock().unwrap();
        if !state.current(identity) {
            return None;
        }
        if !ids.is_empty() {
            state.history.retain(|entry| !ids.contains(&entry.id));
            self.finish_history(&mut state);
        }
        Some(Self::history_snapshot(&state))
    }

    fn history_snapshot(state: &ActiveState) -> HistorySnapshot {
        HistorySnapshot {
            entries: state.history.clone(),
            durable: state.history_durable,
            revision: state.history_revision,
        }
    }

    fn finish_history(&self, state: &mut ActiveState) {
        state.history_revision += 1;
        self.persist_history(state);
    }

    fn persist_history(&self, state: &mut ActiveState) {
        let file = HistoryFile {
            format_version: 2,
            identity: state.snapshot.as_ref().unwrap().identity.clone(),
            entries: state.history.clone(),
        };
        let path = self.history_path();
        state.history_durable = PreparedFile::json(&path, &file)
            .and_then(PreparedFile::replace)
            .is_ok();
        if !state.history_durable {
            // A previous snapshot for the same identity may now be incorrect.
            // Best effort eviction also prevents reusing that cache on restart.
            // The result of the remote operation is independent of this error.
            if fs::remove_file(&path).is_ok() {
                let _ = sync_parent(&path);
            }
            eprintln!("could not persist history; it is unavailable for deletion until refreshed");
        }
    }

    pub fn register_temporary(&self, path: PathBuf) {
        self.temporary_paths.lock().unwrap().insert(path);
    }

    pub fn take_temporary(&self, path: &Path) -> bool {
        self.temporary_paths.lock().unwrap().remove(path)
    }
}
