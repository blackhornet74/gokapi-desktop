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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checkpoint: Option<String>,
    entries: Vec<HistoryEntry>,
}

#[derive(Default)]
struct HistoryCache {
    entries: Vec<HistoryEntry>,
    revision: u64,
    /// Identifies a verified snapshot flushed to disk. While requests are
    /// pending, only this process may trust it; the on-disk proof is revoked.
    checkpoint: Option<String>,
    pending: usize,
    needs_refresh: bool,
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
    history: HistoryCache,
    recovery: Option<Recovery>,
}

impl ActiveState {
    fn admit(
        &self,
        expected: &ConnectionIdentity,
        delete_ids: Option<&[String]>,
    ) -> Result<&Arc<ConnectionSnapshot>, CommandError> {
        let snapshot = self
            .snapshot
            .as_ref()
            .ok_or_else(|| CommandError::new("unauthorized"))?;
        if &snapshot.identity != expected {
            return Err(CommandError::new("stale_connection"));
        }
        if let Some(ids) = delete_ids {
            if self.history.checkpoint.is_none() {
                return Err(CommandError::new("history_unavailable"));
            }
            if !ids
                .iter()
                .all(|id| self.history.entries.iter().any(|entry| &entry.id == id))
            {
                return Err(CommandError::new("stale_profile"));
            }
        }
        Ok(snapshot)
    }
}

pub enum HistoryRequestKind<'a> {
    Refresh,
    Upload,
    Delete(&'a [String]),
}

pub enum HistoryUpdate<'a> {
    Refresh(Vec<HistoryEntry>),
    Upload(HistoryEntry),
    Delete {
        confirmed: &'a [String],
        uncertain: bool,
    },
}

pub struct HistoryRequest<'a> {
    app: &'a AppState,
    snapshot: Arc<ConnectionSnapshot>,
    revision: u64,
    mutates_remote: bool,
    finished: bool,
}

impl HistoryRequest<'_> {
    pub fn snapshot(&self) -> Arc<ConnectionSnapshot> {
        Arc::clone(&self.snapshot)
    }

    fn matches(&self, state: &ActiveState) -> bool {
        state
            .snapshot
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &self.snapshot))
    }

    pub fn is_current(&self) -> bool {
        self.matches(&self.app.active.lock().unwrap())
    }

    pub fn can_delete(&self, id: &String) -> bool {
        let state = self.app.active.lock().unwrap();
        self.matches(&state)
            && state
                .admit(&self.snapshot.identity, Some(std::slice::from_ref(id)))
                .is_ok()
    }

    pub fn finish(mut self, update: HistoryUpdate<'_>) -> Option<HistorySnapshot> {
        self.finished = true;
        self.app.finish_history_request(&self, Some(update))
    }
}

impl Drop for HistoryRequest<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.app.finish_history_request(self, None);
        }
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

fn history_checkpoint_path(history_path: &Path) -> PathBuf {
    history_path.with_extension("checkpoint.json")
}

fn load_history(path: &Path, snapshot: Option<&ConnectionSnapshot>) -> Option<HistoryCache> {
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
    if let Some(checkpoint) = &file.checkpoint {
        let committed = read_json::<String>(&history_checkpoint_path(path)).ok()??;
        if *checkpoint != committed {
            return None;
        }
    }
    Some(HistoryCache {
        entries: file.entries,
        // An older V2 cache can still be shown offline, but its validity
        // after a failed write cannot be established without a fresh sync.
        needs_refresh: file.checkpoint.is_none(),
        checkpoint: file.checkpoint,
        ..HistoryCache::default()
    })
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
                history: history.unwrap_or_default(),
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
            history: state.history.entries.clone(),
            connection_revision: state
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.identity.connection_revision.clone()),
            connection_suspended: !key_present
                && (!matches!(state.manifest, ManifestState::Missing) || state.recovery.is_some()),
            connection_blocked: matches!(state.manifest, ManifestState::Blocked)
                || state.recovery.is_some(),
            history_durable: state.history.checkpoint.is_some(),
            history_revision: state.history.revision,
        }
    }

    pub fn view(&self) -> ConnectionView {
        self.view_locked(&self.active.lock().unwrap())
    }

    pub fn current_snapshot(
        &self,
        expected: &ConnectionIdentity,
    ) -> Result<Arc<ConnectionSnapshot>, CommandError> {
        let state = self.active.lock().unwrap();
        Ok(Arc::clone(state.admit(expected, None)?))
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
        let mut history =
            load_history(&self.history_path(), snapshot.as_deref()).unwrap_or_default();
        let mut state = self.active.lock().unwrap();
        if state.recovery.is_some() && snapshot.is_none() && !matches!(disk, ManifestState::Missing)
        {
            return self.view_locked(&state);
        }
        state.recovery = None;
        state.manifest = disk;
        state.snapshot = snapshot;
        history.revision = state.history.revision + 1;
        state.history = history;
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
            state.history = HistoryCache {
                revision: state.history.revision + 1,
                ..HistoryCache::default()
            };
            return Err(CommandError::new("connection_uncertain"));
        }
        state.manifest = ManifestState::Known(Box::new(candidate));
        if changed {
            state.history = HistoryCache {
                revision: state.history.revision + 1,
                ..HistoryCache::default()
            };
            self.persist_history(&snapshot.identity, &mut state.history);
            self.publish_history_checkpoint(&mut state.history);
        }
        state.snapshot = Some(snapshot);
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

    /// Admits against the same snapshot and, for deletes, durable history, then
    /// revokes restart trust before a request can change or refresh that cache.
    pub fn begin_history_request(
        &self,
        expected: &ConnectionIdentity,
        kind: HistoryRequestKind<'_>,
    ) -> Result<HistoryRequest<'_>, CommandError> {
        let mut state = self.active.lock().unwrap();
        let delete_ids = match kind {
            HistoryRequestKind::Delete(ids) => Some(ids),
            _ => None,
        };
        let snapshot = Arc::clone(state.admit(expected, delete_ids)?);
        if state.history.pending == 0 {
            let path = history_checkpoint_path(&self.history_path());
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            sync_parent(&path)?;
        }
        state.history.pending += 1;
        Ok(HistoryRequest {
            app: self,
            snapshot,
            revision: state.history.revision,
            mutates_remote: !matches!(kind, HistoryRequestKind::Refresh),
            finished: false,
        })
    }

    fn finish_history_request(
        &self,
        request: &HistoryRequest<'_>,
        update: Option<HistoryUpdate<'_>>,
    ) -> Option<HistorySnapshot> {
        let mut state = self.active.lock().unwrap();
        if !request.matches(&state) {
            return None;
        }
        let history = &mut state.history;
        history.pending -= 1;
        let identity = &request.snapshot.identity;
        let publish = match update {
            Some(HistoryUpdate::Refresh(entries))
                if history.revision == request.revision
                    && entries.iter().all(|entry| &entry.identity == identity) =>
            {
                let mut ids = HashSet::new();
                history.entries = entries
                    .into_iter()
                    .filter(|entry| !entry.id.is_empty() && ids.insert(entry.id.clone()))
                    .collect();
                history.needs_refresh = false;
                self.write_history_update(identity, history);
                true
            }
            Some(HistoryUpdate::Upload(entry)) if &entry.identity == identity => {
                history.entries.retain(|row| row.id != entry.id);
                history.entries.insert(0, entry);
                history.entries.truncate(MAX_HISTORY);
                self.write_history_update(identity, history);
                true
            }
            Some(HistoryUpdate::Delete {
                confirmed,
                uncertain,
            }) => {
                // Only confirmed removals change the visible rows. An unknown
                // remote outcome must not renew authority for the other IDs.
                if uncertain {
                    history.require_refresh();
                }
                if !confirmed.is_empty() {
                    history
                        .entries
                        .retain(|entry| !confirmed.contains(&entry.id));
                    self.write_history_update(identity, history);
                }
                true
            }
            _ => {
                if request.mutates_remote {
                    history.require_refresh();
                }
                false
            }
        };
        // A concurrent refresh or completion cannot republish restart trust
        // while another admitted request may still change the server or cache.
        if history.pending == 0 {
            self.publish_history_checkpoint(history);
        }
        publish.then(|| HistorySnapshot {
            entries: history.entries.clone(),
            durable: history.checkpoint.is_some(),
            revision: history.revision,
        })
    }

    fn write_history_update(&self, identity: &ConnectionIdentity, history: &mut HistoryCache) {
        history.revision += 1;
        self.persist_history(identity, history);
    }

    fn persist_history(&self, identity: &ConnectionIdentity, history: &mut HistoryCache) {
        let checkpoint = uuid::Uuid::new_v4().to_string();
        let file = HistoryFile {
            format_version: 2,
            identity: identity.clone(),
            checkpoint: Some(checkpoint.clone()),
            entries: history.entries.clone(),
        };
        history.checkpoint = None;
        if PreparedFile::json(&self.history_path(), &file)
            .and_then(PreparedFile::replace)
            .is_err()
        {
            eprintln!("could not persist history; it is unavailable for deletion until refreshed");
        } else if !history.needs_refresh {
            history.checkpoint = Some(checkpoint);
        }
    }

    fn publish_history_checkpoint(&self, history: &mut HistoryCache) {
        if let Some(checkpoint) = &history.checkpoint {
            let path = history_checkpoint_path(&self.history_path());
            if PreparedFile::json(&path, checkpoint)
                .and_then(PreparedFile::replace)
                .is_err()
            {
                history.checkpoint = None;
                eprintln!("could not commit the history checkpoint");
            }
        }
    }

    pub fn register_temporary(&self, path: PathBuf) {
        self.temporary_paths.lock().unwrap().insert(path);
    }

    pub fn take_temporary(&self, path: &Path) -> bool {
        self.temporary_paths.lock().unwrap().remove(path)
    }
}

impl HistoryCache {
    fn require_refresh(&mut self) {
        self.needs_refresh = true;
        self.checkpoint = None;
        self.revision += 1;
    }
}
