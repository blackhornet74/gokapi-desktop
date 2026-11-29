use super::*;
use std::sync::atomic::Ordering;
use std::sync::Barrier;

pub(crate) struct Sandbox(pub PathBuf);

impl Sandbox {
    pub(crate) fn new() -> Self {
        let path = std::env::temp_dir().join(format!("gokapi-state-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub(crate) fn store(&self) -> Arc<TestStore> {
        Arc::new(TestStore::new(&self.0))
    }

    pub(crate) fn open(&self) -> AppState {
        AppState::new_with_store(self.0.clone(), self.store())
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    BeforeSave(KeySource),
    AfterSave(KeySource),
    Verify(KeySource),
}

/// Models the keyring as a separate persistent store. A fresh instance can
/// reopen both stores without sharing process memory or using an OS keyring.
pub(crate) struct TestStore {
    file: SystemCredentialStore,
    keyring: SystemCredentialStore,
    unavailable: AtomicBool,
    cleanup_fails: AtomicBool,
    fault: Mutex<Option<Fault>>,
    loads: Mutex<Vec<(KeySource, u8)>>,
    pub(crate) preparation: Mutex<Option<Arc<(Barrier, Barrier)>>>,
}

impl TestStore {
    fn new(path: &Path) -> Self {
        Self {
            file: SystemCredentialStore::new(path.to_owned()),
            keyring: SystemCredentialStore::new(path.join("simulated-keyring")),
            unavailable: AtomicBool::new(false),
            cleanup_fails: AtomicBool::new(false),
            fault: Mutex::new(None),
            loads: Mutex::new(Vec::new()),
            preparation: Mutex::new(None),
        }
    }

    fn backend(&self, source: KeySource) -> &SystemCredentialStore {
        match source {
            KeySource::File => &self.file,
            KeySource::Keyring => &self.keyring,
        }
    }

    fn available(&self, source: KeySource) -> Result<(), String> {
        if source == KeySource::Keyring && self.unavailable.load(Ordering::Relaxed) {
            return Err("simulated keyring unavailable".into());
        }
        Ok(())
    }
}

impl CredentialStore for TestStore {
    fn save(&self, source: KeySource, slot: u8, record: &StoredCredential) -> Result<(), String> {
        self.available(source)?;
        let preparation = self.preparation.lock().unwrap().take();
        if let Some(barriers) = preparation {
            barriers.0.wait();
            barriers.1.wait();
        }
        let fault = *self.fault.lock().unwrap();
        if fault == Some(Fault::BeforeSave(source)) {
            return Err("simulated failure before writing slot".into());
        }
        self.backend(source).save(KeySource::File, slot, record)?;
        if fault == Some(Fault::AfterSave(source)) {
            return Err("simulated failure after writing slot".into());
        }
        Ok(())
    }

    fn load(&self, source: KeySource, slot: u8) -> Result<StoredCredential, String> {
        self.loads.lock().unwrap().push((source, slot));
        self.available(source)?;
        let mut record = self.backend(source).load(KeySource::File, slot)?;
        if *self.fault.lock().unwrap() == Some(Fault::Verify(source)) {
            record.connection_revision = uuid::Uuid::new_v4().to_string();
        }
        Ok(record)
    }

    fn remove(&self, source: KeySource, slot: u8) -> Result<(), String> {
        self.available(source)?;
        if self.cleanup_fails.load(Ordering::Relaxed) {
            return Err("simulated cleanup failure".into());
        }
        self.backend(source).remove(KeySource::File, slot)
    }
}

pub(crate) fn settings(url: &str) -> Settings {
    Settings {
        server_url: url.into(),
        ..Settings::default()
    }
}

pub(crate) fn activate(
    state: &AppState,
    settings: Settings,
    key: &str,
    fallback: bool,
    previous: Option<&ConnectionIdentity>,
) -> ConnectionIdentity {
    let (view, changed) = state
        .save_connection(settings, key, fallback, previous)
        .unwrap();
    assert!(changed);
    identity(&view)
}

pub(crate) fn identity(view: &ConnectionView) -> ConnectionIdentity {
    ConnectionIdentity {
        server_url: view.settings.server_url.clone(),
        connection_revision: view.connection_revision.clone().unwrap(),
    }
}

pub(crate) fn row(identity: &ConnectionIdentity, id: &str) -> HistoryEntry {
    HistoryEntry {
        id: id.into(),
        name: "same-name.txt".into(),
        url: format!("{}d?id={id}", identity.server_url),
        time: "2026-11-28T10:00:00Z".into(),
        downloads: 0,
        last_download: None,
        expires_at: None,
        identity: identity.clone(),
    }
}

impl AppState {
    pub(crate) fn admit(
        &self,
        expected: &ConnectionIdentity,
        ids: Option<&[String]>,
    ) -> Result<(Arc<ConnectionSnapshot>, u64), CommandError> {
        let state = self.active.lock().unwrap();
        Ok((
            Arc::clone(state.admit(expected, ids)?),
            state.history.revision,
        ))
    }

    pub(crate) fn add_history(&self, entry: HistoryEntry) -> Option<HistorySnapshot> {
        self.begin_history_request(&entry.identity, HistoryRequestKind::Upload)
            .ok()?
            .finish(HistoryUpdate::Upload(entry))
    }

    fn replace_history(
        &self,
        identity: &ConnectionIdentity,
        revision: u64,
        entries: Vec<HistoryEntry>,
    ) -> Option<HistorySnapshot> {
        let request = self
            .begin_history_request(identity, HistoryRequestKind::Refresh)
            .ok()?;
        if request.revision != revision {
            return None;
        }
        request.finish(HistoryUpdate::Refresh(entries))
    }

    #[cfg(windows)]
    pub(crate) fn remove_history(
        &self,
        identity: &ConnectionIdentity,
        ids: &[String],
    ) -> Option<HistorySnapshot> {
        self.begin_history_request(identity, HistoryRequestKind::Delete(ids))
            .ok()?
            .finish(HistoryUpdate::Delete {
                confirmed: ids,
                uncertain: false,
            })
    }
}

fn manifest(state: &AppState) -> ConnectionManifest {
    let ManifestState::Known(manifest) = read_manifest(&state.manifest_path()) else {
        panic!("expected a recognized manifest");
    };
    *manifest
}

const A: &str = "https://example.invalid/a/";
const B: &str = "https://example.invalid/b/";
const KEY_A: &str = "fixture-a";
const KEY_B: &str = "fixture-b";

#[test]
fn two_legacy_boots_keep_every_file_and_rebuild_only_the_new_history() {
    for schema in [None, Some(0), Some(1)] {
        let dir = Sandbox::new();
        let mut legacy = serde_json::json!({
            "serverUrl": A, "days": 17, "downloads": 2, "language": "it", "refreshSeconds": 300,
        });
        if let Some(schema) = schema {
            legacy["historySchema"] = schema.into();
        }
        let mut old_row = serde_json::to_value(row(
            &ConnectionIdentity {
                server_url: A.into(),
                connection_revision: uuid::Uuid::new_v4().to_string(),
            },
            "same-id",
        ))
        .unwrap();
        if schema != Some(1) {
            old_row
                .as_object_mut()
                .unwrap()
                .remove("connectionRevision");
        }
        let files = [
            ("settings.json", serde_json::to_vec(&legacy).unwrap()),
            ("history.json", serde_json::to_vec(&[old_row]).unwrap()),
            ("api-key", b"ambiguous-legacy-fixture".to_vec()),
        ];
        for (name, bytes) in &files {
            fs::write(dir.0.join(name), bytes).unwrap();
        }
        for _ in 0..2 {
            let state = dir.open();
            let view = state.view();
            assert!(!view.key_present && view.history.is_empty());
            assert_eq!(view.settings.refresh_seconds, 300);
            assert!(!state.manifest_path().exists());
            assert!(state.credential_store.load(KeySource::File, 0).is_err());
        }
        let state = dir.open();
        let pending = state.view().settings;
        let b = activate(&state, pending.clone(), KEY_B, true, None);
        assert_eq!(state.view().settings, pending);
        assert!(state.view().history.is_empty());
        let (_, revision) = state.admit(&b, None).unwrap();
        let entry = row(&b, "same-id");
        assert!(
            state
                .replace_history(&b, revision, vec![entry.clone()])
                .unwrap()
                .durable
        );
        assert_eq!(dir.open().view().history, vec![entry]);
        for (name, bytes) in files {
            assert!(fs::read(dir.0.join(name)).unwrap() == bytes);
        }
    }
}

#[test]
fn future_or_unreadable_manifest_is_suspended_and_preserved() {
    for future in [false, true] {
        let dir = Sandbox::new();
        let state = dir.open();
        let _ = activate(&state, settings(A), KEY_A, true, None);
        let mut document = manifest(&state);
        document.format_version = 3;
        let bytes = if future {
            serde_json::to_vec(&document).unwrap()
        } else {
            b"incomplete".to_vec()
        };
        fs::write(state.manifest_path(), &bytes).unwrap();
        let reopened = dir.open();
        assert!(reopened.view().connection_blocked);
        assert!(reopened.retry_connection().connection_suspended);
        let result = reopened.save_connection(settings(B), KEY_B, true, None);
        assert!(matches!(result, Err(error) if error.code == "connection_blocked"));
        assert!(fs::read(reopened.manifest_path()).unwrap() == bytes);
    }
}

#[test]
fn slot_failures_and_interruption_before_manifest_commit_leave_the_previous_state() {
    for source in [KeySource::Keyring, KeySource::File] {
        for initial in [true, false] {
            let dir = Sandbox::new();
            let store = dir.store();
            let state = AppState::new_with_store(dir.0.clone(), store.clone());
            let fallback = source == KeySource::File;
            let previous = (!initial).then(|| activate(&state, settings(A), KEY_A, fallback, None));
            for fault in [
                Fault::BeforeSave(source),
                Fault::AfterSave(source),
                Fault::Verify(source),
            ] {
                *store.fault.lock().unwrap() = Some(fault);
                assert!(state
                    .save_connection(settings(B), KEY_B, fallback, previous.as_ref())
                    .is_err());
                for view in [state.view(), dir.open().view()] {
                    assert_eq!(
                        view.connection_revision,
                        previous
                            .as_ref()
                            .map(|identity| identity.connection_revision.clone())
                    );
                }
            }
            *store.fault.lock().unwrap() = None;
            assert!(state
                .save_with(settings(B), KEY_B, fallback, previous.as_ref(), |_| {
                    Err(io::Error::other("before replacement"))
                })
                .is_err());
            assert_eq!(
                state.view().connection_revision,
                dir.open().view().connection_revision
            );
            if let Some(previous) = previous {
                assert!(dir.open().admit(&previous, None).unwrap().0.api_key == KEY_A);
            } else {
                assert!(!dir.open().view().key_present);
            }
        }
    }
}

#[test]
fn after_replacement_reopen_reads_new_pair_and_bootstrap_resolves_uncertainty() {
    for source in [KeySource::Keyring, KeySource::File] {
        for initial in [true, false] {
            let dir = Sandbox::new();
            let state = dir.open();
            let fallback = source == KeySource::File;
            let previous = (!initial).then(|| activate(&state, settings(A), KEY_A, fallback, None));
            if let Some(a) = &previous {
                assert!(state.add_history(row(a, "same-id")).is_some());
            }
            let result = state.save_with(settings(B), KEY_B, fallback, previous.as_ref(), |file| {
                file.replace()?;
                let reopened = dir.open();
                assert!(reopened.view().key_present);
                assert_eq!(reopened.view().settings.server_url, B);
                assert!(reopened.view().history.is_empty());
                Err(io::Error::other("after replacement; before publication"))
            });
            assert!(matches!(result, Err(error) if error.code == "connection_uncertain"));
            let candidate = manifest(&state);
            assert!(state.view().connection_blocked);
            assert!(state.admit(&candidate.identity, None).is_err());
            if let Some(a) = &previous {
                assert!(state.admit(a, None).is_err());
                assert!(state
                    .credential_store
                    .load(source, 1 - candidate.credential_slot)
                    .is_ok());
            }
            let (recovered, cleanup) = state.bootstrap();
            assert!(cleanup);
            assert_eq!(identity(&recovered), candidate.identity);
            assert!(state.admit(&candidate.identity, None).unwrap().0.api_key == KEY_B);
            state.cleanup_current();
            assert!(state
                .credential_store
                .load(source, 1 - candidate.credential_slot)
                .is_err());
        }
    }
}

#[test]
fn retry_reads_only_the_named_slot_and_reconfiguration_does_not_overwrite_it() {
    let dir = Sandbox::new();
    let store = dir.store();
    let state = AppState::new_with_store(dir.0.clone(), store.clone());
    let a = activate(&state, settings(A), KEY_A, false, None);
    let old = manifest(&state);
    let record = store.load(KeySource::Keyring, old.credential_slot).unwrap();
    store
        .save(KeySource::File, old.credential_slot, &record)
        .unwrap();
    store
        .remove(KeySource::Keyring, old.credential_slot)
        .unwrap();
    let reopened_store = dir.store();
    let restarted = AppState::new_with_store(dir.0.clone(), reopened_store.clone());
    assert!(restarted.view().connection_suspended);
    assert!(restarted.admit(&a, None).is_err());
    let mut discordant = record.clone();
    discordant.server_url = B.into();
    reopened_store
        .save(KeySource::Keyring, old.credential_slot, &discordant)
        .unwrap();
    assert!(restarted.retry_connection().connection_suspended);
    assert_eq!(
        *reopened_store.loads.lock().unwrap(),
        vec![(KeySource::Keyring, old.credential_slot); 2]
    );
    reopened_store
        .save(KeySource::Keyring, old.credential_slot, &record)
        .unwrap();
    assert_eq!(identity(&restarted.retry_connection()), a);

    reopened_store.unavailable.store(true, Ordering::Relaxed);
    let suspended = AppState::new_with_store(dir.0.clone(), reopened_store.clone());
    assert!(suspended.view().connection_suspended);
    let result = suspended.save_with(settings(B), KEY_B, true, None, |_| {
        Err(io::Error::other("before replacing suspended manifest"))
    });
    assert!(result.is_err());
    assert_eq!(manifest(&suspended).credential_slot, old.credential_slot);
    reopened_store.unavailable.store(false, Ordering::Relaxed);
    assert_eq!(identity(&suspended.retry_connection()), a);
}

#[test]
fn fallback_is_explicit_and_cleanup_does_not_control_activation() {
    let dir = Sandbox::new();
    let store = dir.store();
    let state = AppState::new_with_store(dir.0.clone(), store.clone());
    let a = activate(&state, settings(A), KEY_A, false, None);
    let old_slot = manifest(&state).credential_slot;
    store.unavailable.store(true, Ordering::Relaxed);
    let refusal = state.save_connection(settings(B), KEY_B, false, Some(&a));
    assert!(matches!(refusal, Err(error) if error.code == "keyring_unavailable"));
    assert_eq!(identity(&state.view()), a);
    assert!(store.load(KeySource::File, 1 - old_slot).is_err());
    let b = activate(&state, settings(B), KEY_B, true, Some(&a));
    assert_eq!(state.view().key_source, Some("file"));
    assert_eq!(identity(&dir.open().view()), b);
    store.unavailable.store(false, Ordering::Relaxed);
    assert!(store.load(KeySource::Keyring, old_slot).is_ok());
    assert_eq!(dir.open().view().key_source, Some("file"));
    store.cleanup_fails.store(true, Ordering::Relaxed);
    let c = activate(&state, settings(B), KEY_A, false, Some(&b));
    state.cleanup_current();
    let manifest = manifest(&state);
    assert_eq!(manifest.credential_source, KeySource::Keyring);
    assert_eq!(identity(&dir.open().view()), c);
    assert!(store
        .load(KeySource::File, 1 - manifest.credential_slot)
        .is_ok());
    store.cleanup_fails.store(false, Ordering::Relaxed);
    state.cleanup_current();
    assert!(store
        .load(KeySource::File, 1 - manifest.credential_slot)
        .is_err());
    assert!(store
        .load(KeySource::Keyring, manifest.credential_slot)
        .is_ok());
}

#[test]
fn settings_only_keep_identity_slot_cache_and_revision() {
    let dir = Sandbox::new();
    let store = dir.store();
    let state = AppState::new_with_store(dir.0.clone(), store.clone());
    let a = activate(&state, settings(A), KEY_A, false, None);
    let previous = manifest(&state);
    let history = state.add_history(row(&a, "kept")).unwrap();
    store.unavailable.store(true, Ordering::Relaxed);
    let settings = Settings {
        language: "it".into(),
        refresh_seconds: 0,
        ..settings(A)
    };
    let (after, changed) = state
        .save_connection(settings.clone(), "", false, Some(&a))
        .unwrap();
    assert!(!changed);
    assert_eq!(after.settings, settings);
    assert_eq!(identity(&after), a);
    assert_eq!(after.history, history.entries);
    assert_eq!(after.history_revision, history.revision);
    assert_eq!(manifest(&state).credential_slot, previous.credential_slot);
    assert!(dir.open().admit(&a, None).unwrap().0.api_key == KEY_A);
}

#[test]
fn unpersisted_history_does_not_authorize_delete_and_refresh_restores_it() {
    let dir = Sandbox::new();
    let state = dir.open();
    let a = activate(&state, settings(A), KEY_A, true, None);
    fs::remove_file(state.history_path()).unwrap();
    fs::create_dir(state.history_path()).unwrap();
    let entry = row(&a, "local-only");
    assert!(!state.add_history(entry.clone()).unwrap().durable);
    let ids = [entry.id.clone()];
    assert!(
        matches!(state.admit(&a, Some(&ids)), Err(error) if error.code == "history_unavailable")
    );
    assert!(dir.open().view().history.is_empty());
    fs::remove_dir(state.history_path()).unwrap();
    let (_, revision) = state.admit(&a, None).unwrap();
    assert!(
        state
            .replace_history(&a, revision, vec![entry.clone()])
            .unwrap()
            .durable
    );
    assert!(state.admit(&a, Some(&ids)).is_ok());
    assert_eq!(dir.open().view().history, vec![entry]);
}

#[cfg(windows)]
#[test]
fn a_locked_stale_history_file_cannot_authorize_delete_after_reopening() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = Sandbox::new();
    let state = dir.open();
    let a = activate(&state, settings(A), KEY_A, true, None);
    let removed_ids = [String::from("removed")];
    assert!(state.add_history(row(&a, &removed_ids[0])).unwrap().durable);
    assert!(state.admit(&a, Some(&removed_ids)).is_ok());

    let path = state.history_path();
    let old_bytes = fs::read(&path).unwrap();
    // FILE_SHARE_READ: readers can still open this file, but replacement and
    // deletion fail while the handle is open.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    let result = state.remove_history(&a, &removed_ids).unwrap();
    assert!(!result.durable && result.entries.is_empty());
    assert!(state.admit(&a, Some(&removed_ids)).is_err());
    assert!(fs::read(&path).unwrap() == old_bytes);
    drop(held);
    drop(state);

    let reopened = dir.open();
    assert_eq!(identity(&reopened.view()), a);
    assert!(
        reopened.admit(&a, Some(&removed_ids)).is_err(),
        "the surviving stale file must not authorize a delete after restart"
    );
    assert!(reopened.view().history.is_empty());
    let (_, revision) = reopened.admit(&a, None).unwrap();
    let current = row(&a, "current");
    assert!(
        reopened
            .replace_history(&a, revision, vec![current.clone()])
            .unwrap()
            .durable
    );
    let recovered = dir.open();
    assert_eq!(recovered.view().history, vec![current.clone()]);
    assert!(recovered.admit(&a, Some(&removed_ids)).is_err());
    assert!(recovered.admit(&a, Some(&[current.id])).is_ok());
}

#[test]
fn history_from_older_v2_builds_stays_visible_offline_but_requires_a_refresh_for_delete() {
    let dir = Sandbox::new();
    let state = dir.open();
    let a = activate(&state, settings(A), KEY_A, true, None);
    let old = row(&a, "old");
    let path = state.history_path();
    fs::remove_file(history_checkpoint_path(&path)).unwrap();
    PreparedFile::json(
        &path,
        &HistoryFile {
            format_version: 2,
            identity: a.clone(),
            checkpoint: None,
            entries: vec![old.clone()],
        },
    )
    .unwrap()
    .replace()
    .unwrap();
    drop(state);

    let reopened = dir.open();
    assert_eq!(reopened.view().history, vec![old.clone()]);
    assert!(reopened
        .admit(&a, Some(std::slice::from_ref(&old.id)))
        .is_err());
    let uploaded = row(&a, "new");
    let after_upload = reopened.add_history(uploaded.clone()).unwrap();
    assert_eq!(after_upload.entries, vec![uploaded.clone(), old.clone()]);
    assert!(!after_upload.durable);
    assert!(dir
        .open()
        .admit(&a, Some(std::slice::from_ref(&old.id)))
        .is_err());

    let result = reopened
        .replace_history(&a, after_upload.revision, vec![uploaded.clone()])
        .unwrap();
    assert!(result.durable);
    let recovered = dir.open();
    assert_eq!(recovered.view().history, vec![uploaded.clone()]);
    assert!(recovered.admit(&a, Some(&[old.id])).is_err());
    assert!(recovered.admit(&a, Some(&[uploaded.id])).is_ok());
}

#[test]
fn mixed_or_corrupt_history_is_ignored_after_reopening() {
    let dir = Sandbox::new();
    let state = dir.open();
    let a = activate(&state, settings(A), KEY_A, true, None);
    let legacy = ConnectionIdentity {
        server_url: a.server_url.clone(),
        connection_revision: uuid::Uuid::new_v4().to_string(),
    };
    let file = HistoryFile {
        format_version: 2,
        identity: a.clone(),
        checkpoint: None,
        entries: vec![row(&a, "known"), row(&legacy, "same-id")],
    };
    PreparedFile::json(&state.history_path(), &file)
        .unwrap()
        .replace()
        .unwrap();
    let reopened = dir.open();
    assert!(reopened.view().history.is_empty());
    assert!(!reopened.view().history_durable);
    assert!(
        matches!(reopened.admit(&a, Some(&["known".into()])), Err(error) if error.code == "history_unavailable")
    );
}

#[test]
fn cleanup_cannot_remove_either_slot_with_an_indeterminate_manifest() {
    let dir = Sandbox::new();
    let state = dir.open();
    let a = activate(&state, settings(A), KEY_A, true, None);
    let original = manifest(&state);
    let path = state.manifest_path();
    let result = state.save_with(settings(B), KEY_B, true, Some(&a), |candidate| {
        candidate.replace()?;
        fs::write(&path, b"simulated unreadable manifest")?;
        Err(io::Error::other("indeterminate replacement"))
    });
    assert!(matches!(result, Err(error) if error.code == "connection_uncertain"));
    let (blocked, cleanup) = state.bootstrap();
    assert!(blocked.connection_blocked && !cleanup);
    assert!(state.admit(&a, None).is_err());
    state.cleanup_current();
    assert!(state.credential_store.load(KeySource::File, 0).is_ok());
    assert!(state.credential_store.load(KeySource::File, 1).is_ok());
    assert!(dir.open().view().connection_blocked);
    PreparedFile::json(&path, &original)
        .unwrap()
        .replace()
        .unwrap();
    assert_eq!(identity(&state.bootstrap().0), a);
}

#[test]
fn suspended_file_reconfiguration_error_preserves_the_referenced_slot() {
    let dir = Sandbox::new();
    let state = dir.open();
    let a = activate(&state, settings(A), KEY_A, true, None);
    let old = manifest(&state);
    let store = dir.store();
    let record = store.load(KeySource::File, old.credential_slot).unwrap();
    *store.fault.lock().unwrap() = Some(Fault::Verify(KeySource::File));
    let suspended = AppState::new_with_store(dir.0.clone(), store.clone());
    assert!(suspended.view().connection_suspended);
    *store.fault.lock().unwrap() = None;
    assert!(suspended
        .save_with(settings(B), KEY_B, true, None, |_| {
            Err(io::Error::other("before replacement"))
        })
        .is_err());
    assert!(store.load(KeySource::File, old.credential_slot).unwrap() == record);
    assert_eq!(identity(&suspended.bootstrap().0), a);
}
