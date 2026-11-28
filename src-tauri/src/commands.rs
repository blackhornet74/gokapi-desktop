use std::collections::HashSet;
use std::future::Future;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tokio_util::sync::CancellationToken;

use crate::credentials::{KeySource, StoredCredential};
use crate::error::CommandError;
use crate::gokapi::{self, DeleteOutcome, UploadOptions};
use crate::state::{AppState, ConnectionManifest, ConnectionSnapshot, HistoryEntry, Settings};
use crate::zip;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    settings: Settings,
    key_present: bool,
    key_source: Option<&'static str>,
    history: Vec<HistoryEntry>,
    version: String,
    connection_revision: Option<String>,
    connection_suspended: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveConnectionResult {
    connection_changed: bool,
    view: Bootstrap,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadResult {
    entry: Option<HistoryEntry>,
    stale: bool,
    connection_revision: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteResult {
    history: Option<Vec<HistoryEntry>>,
    stale: bool,
    connection_revision: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DeleteStatus {
    Deleted,
    AlreadyAbsent,
    Failed,
    NotAttempted,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteEntryResult {
    id: String,
    status: DeleteStatus,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkDeleteResult {
    history: Option<Vec<HistoryEntry>>,
    stale: bool,
    connection_revision: String,
    outcomes: Vec<DeleteEntryResult>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    history: Option<Vec<HistoryEntry>>,
    logs_available: Option<bool>,
    stale: bool,
    connection_revision: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedImage {
    path: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadJob {
    id: String,
    path: String,
    name: String,
    is_folder: bool,
    temporary: bool,
    connection_revision: String,
    options: UploadOptions,
}

fn validated(mut settings: Settings) -> Result<Settings, CommandError> {
    let server = gokapi::normalize_server(&settings.server_url)?;
    settings.server_url = server.to_string();
    if !(0..=100_000).contains(&settings.days) || !(0..=100_000).contains(&settings.downloads) {
        return Err(CommandError::new("unsupported"));
    }
    if settings.refresh_seconds != 0 && !(15..=86_400).contains(&settings.refresh_seconds) {
        return Err(CommandError::new("unsupported"));
    }
    settings.language = match settings.language.as_str() {
        "it" => "it".to_string(),
        _ => "en".to_string(),
    };
    Ok(settings)
}

fn public_view(app: &AppHandle, state: &AppState) -> Bootstrap {
    let active = state.active_snapshot();
    let settings = state.settings_view();
    let history = if active.is_some() {
        state.snapshot_history()
    } else {
        Vec::new()
    };
    Bootstrap {
        settings,
        key_present: active.is_some(),
        key_source: active.as_ref().map(|snapshot| snapshot.source.as_str()),
        history,
        version: app.package_info().version.to_string(),
        connection_revision: active
            .as_ref()
            .map(|snapshot| snapshot.connection_revision.clone()),
        connection_suspended: state.connection_suspended(),
    }
}

fn store_credential(
    state: &AppState,
    source: KeySource,
    slot: u8,
    record: StoredCredential,
) -> Result<(), CommandError> {
    let write_error = match state.save_credential(source, slot, &record) {
        Ok(()) => None,
        Err(error) => Some(match source {
            KeySource::Keyring => CommandError::with_detail("keyring_unavailable", error),
            KeySource::File => CommandError::io(error),
        }),
    };
    if let Some(error) = write_error {
        return Err(error);
    }
    let readback = state.read_credential(source, slot).map_err(|error| {
        CommandError::with_detail(
            "invalid_response",
            format!("credential verification failed: {error}"),
        )
    })?;
    if readback != record {
        return Err(CommandError::new("invalid_response"));
    }
    Ok(())
}

#[tauri::command]
pub fn bootstrap(app: AppHandle, state: State<'_, AppState>) -> Bootstrap {
    public_view(&app, &state)
}

#[tauri::command]
pub async fn verify_server(
    server_url: String,
    api_key: String,
) -> Result<gokapi::ServerInfo, CommandError> {
    let server = gokapi::normalize_server(&server_url)?;
    let key = api_key.trim();
    if key.is_empty() {
        return Err(CommandError::new("unauthorized"));
    }
    gokapi::probe(&server, key).await
}

fn prepare_connection(
    state: &AppState,
    settings: Settings,
    api_key: String,
    allow_file_fallback: bool,
    expected_revision: Option<String>,
) -> Result<(ConnectionSnapshot, bool), CommandError> {
    let active = state.active_snapshot();
    match (&active, expected_revision.as_deref()) {
        (Some(snapshot), Some(expected)) if snapshot.connection_revision == expected => {}
        (Some(_), _) => return Err(CommandError::new("stale_connection")),
        (None, None) => {}
        (None, Some(_)) => return Err(CommandError::new("stale_connection")),
    }

    let next = validated(settings)?;
    let new_key = api_key.trim().to_string();
    let has_new_key = !new_key.is_empty();
    if active.is_none() && !has_new_key {
        return Err(CommandError::new("key_required"));
    }
    if let Some(snapshot) = &active {
        if snapshot.server_url != next.server_url && !has_new_key {
            return Err(CommandError::new("key_required"));
        }
    }

    let connection_changed = active.is_none()
        || active
            .as_ref()
            .is_some_and(|snapshot| snapshot.server_url != next.server_url)
        || has_new_key;
    let revision = if connection_changed {
        uuid::Uuid::new_v4().to_string()
    } else {
        active
            .as_ref()
            .expect("preferences require an active connection")
            .connection_revision
            .clone()
    };

    let (source, slot, api_key) = if connection_changed {
        let slot = active.as_ref().map_or(0, |snapshot| 1 - snapshot.slot);
        let record = StoredCredential {
            api_key: new_key,
            server_url: next.server_url.clone(),
            connection_revision: revision.clone(),
        };
        let source = match store_credential(state, KeySource::Keyring, slot, record.clone()) {
            Ok(()) => KeySource::Keyring,
            Err(_error) if allow_file_fallback => {
                store_credential(state, KeySource::File, slot, record)?;
                KeySource::File
            }
            Err(error) => return Err(error),
        };
        let verified = state
            .read_credential(source, slot)
            .map_err(CommandError::io)?;
        (source, slot, verified.api_key)
    } else {
        let snapshot = active.expect("preferences require an active connection");
        (snapshot.source, snapshot.slot, snapshot.api_key)
    };

    let server_url = next.server_url.clone();
    Ok((
        ConnectionSnapshot {
            settings: next,
            server_url,
            connection_revision: revision,
            source,
            slot,
            api_key,
        },
        connection_changed,
    ))
}

#[tauri::command]
pub async fn save_connection(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
    api_key: String,
    allow_file_fallback: bool,
    expected_revision: Option<String>,
) -> Result<SaveConnectionResult, CommandError> {
    let _transaction = state.connection_lock.lock().await;
    let (snapshot, connection_changed) = prepare_connection(
        &state,
        settings,
        api_key,
        allow_file_fallback,
        expected_revision,
    )?;
    let manifest = ConnectionManifest::from_snapshot(&snapshot);
    state
        .write_connection_manifest(&manifest)
        .map_err(|error| CommandError::io(error.to_string()))?;
    state.publish_connection(snapshot, connection_changed);

    let view = public_view(&app, &state);
    Ok(SaveConnectionResult {
        connection_changed,
        view,
    })
}

fn publish_upload_result(
    state: &AppState,
    mut entry: HistoryEntry,
    connection_revision: String,
) -> UploadResult {
    entry.connection_revision = Some(connection_revision.clone());
    if state.add_history_if_current(entry.clone(), &connection_revision) {
        UploadResult {
            entry: Some(entry),
            stale: false,
            connection_revision,
        }
    } else {
        UploadResult {
            entry: None,
            stale: true,
            connection_revision,
        }
    }
}

#[tauri::command]
pub async fn upload_file(
    app: AppHandle,
    state: State<'_, AppState>,
    job: UploadJob,
) -> Result<UploadResult, CommandError> {
    if !(0..=100_000).contains(&job.options.days) || !(0..=100_000).contains(&job.options.downloads)
    {
        return Err(CommandError::new("unsupported"));
    }
    let snapshot = state.admit_connection(&job.connection_revision)?;
    let server = gokapi::normalize_server(&snapshot.server_url)?;
    let key = snapshot.api_key;
    let connection_revision = snapshot.connection_revision.clone();

    let token = CancellationToken::new();
    state
        .jobs
        .lock()
        .unwrap()
        .insert(job.id.clone(), token.clone());

    let mut cleanup: Vec<PathBuf> = Vec::new();
    let is_folder = job.is_folder || std::path::Path::new(&job.path).is_dir();
    let outcome = async {
        let (path, name) = if is_folder {
            let source = PathBuf::from(&job.path);
            let base = source
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.to_string())
                .ok_or_else(|| CommandError::new("unsupported"))?;
            let zip_token = token.clone();
            let zip_path =
                tauri::async_runtime::spawn_blocking(move || zip::zip_folder(&source, &zip_token))
                    .await
                    .map_err(|error| CommandError::io(error.to_string()))??;
            (zip_path, format!("{base}.zip"))
        } else {
            (PathBuf::from(&job.path), job.name.clone())
        };

        if is_folder || job.temporary {
            cleanup.push(path.clone());
        }
        if is_folder {
            state.register_temporary(path.clone());
        }

        gokapi::upload_path(
            &app,
            gokapi::UploadRequest {
                server,
                key,
                path,
                display_name: name,
                options: job.options.clone(),
                job_id: job.id.clone(),
                token,
            },
        )
        .await
    }
    .await;

    state.jobs.lock().unwrap().remove(&job.id);
    for path in cleanup {
        if state.take_temporary(&path) {
            let _ = std::fs::remove_file(path);
        }
    }

    let entry = outcome?;
    Ok(publish_upload_result(&state, entry, connection_revision))
}

#[tauri::command]
pub fn cancel_upload(state: State<'_, AppState>, id: String) {
    if let Some(token) = state.jobs.lock().unwrap().get(&id) {
        token.cancel();
    }
}

#[tauri::command]
pub async fn delete_remote(
    state: State<'_, AppState>,
    id: String,
    connection_revision: String,
) -> Result<DeleteResult, CommandError> {
    let snapshot = state.admit_connection(&connection_revision)?;
    if !state.contains_current_entries(std::slice::from_ref(&id), &connection_revision) {
        return Err(CommandError::new("stale_profile"));
    }
    let server = gokapi::normalize_server(&snapshot.server_url)?;
    gokapi::delete_file(&server, &snapshot.api_key, &id).await?;

    if state.is_connection_current(&connection_revision) {
        let history = state
            .remove_history_if_current(&[id], &connection_revision)
            .unwrap_or_default();
        Ok(DeleteResult {
            history: Some(history),
            stale: false,
            connection_revision,
        })
    } else {
        Ok(DeleteResult {
            history: None,
            stale: true,
            connection_revision,
        })
    }
}

async fn bulk_delete_operation<F, Fut>(
    state: &AppState,
    ids: Vec<String>,
    connection_revision: String,
    delete_one: F,
) -> Result<BulkDeleteResult, CommandError>
where
    F: Fn(ConnectionSnapshot, String) -> Fut,
    Fut: Future<Output = Result<DeleteOutcome, CommandError>>,
{
    let unique: HashSet<&String> = ids.iter().collect();
    if unique.len() != ids.len() {
        return Err(CommandError::new("unsupported"));
    }
    let snapshot = state.admit_connection(&connection_revision)?;
    if !state.contains_current_entries(&ids, &connection_revision) {
        return Err(CommandError::new("stale_profile"));
    }

    let mut confirmed = Vec::new();
    let mut outcomes = Vec::new();
    for id in ids {
        if !state.is_connection_current(&connection_revision) {
            outcomes.push(DeleteEntryResult {
                id,
                status: DeleteStatus::NotAttempted,
            });
            continue;
        }
        let status = match delete_one(snapshot.clone(), id.clone()).await {
            Ok(DeleteOutcome::Deleted) => {
                confirmed.push(id.clone());
                DeleteStatus::Deleted
            }
            Ok(DeleteOutcome::AlreadyAbsent) => {
                confirmed.push(id.clone());
                DeleteStatus::AlreadyAbsent
            }
            Err(_) => DeleteStatus::Failed,
        };
        outcomes.push(DeleteEntryResult { id, status });
    }

    if state.is_connection_current(&connection_revision) {
        let history = state
            .remove_history_if_current(&confirmed, &connection_revision)
            .unwrap_or_default();
        Ok(BulkDeleteResult {
            history: Some(history),
            stale: false,
            connection_revision,
            outcomes,
        })
    } else {
        Ok(BulkDeleteResult {
            history: None,
            stale: true,
            connection_revision,
            outcomes,
        })
    }
}

#[tauri::command]
pub async fn delete_remote_many(
    state: State<'_, AppState>,
    ids: Vec<String>,
    connection_revision: String,
) -> Result<BulkDeleteResult, CommandError> {
    bulk_delete_operation(
        &state,
        ids,
        connection_revision,
        |snapshot, id| async move {
            let server = gokapi::normalize_server(&snapshot.server_url)?;
            gokapi::delete_file(&server, &snapshot.api_key, &id).await
        },
    )
    .await
}

async fn sync_operation<F, Fut>(
    state: &AppState,
    connection_revision: String,
    fetch_history: F,
) -> Result<SyncResult, CommandError>
where
    F: FnOnce(ConnectionSnapshot) -> Fut,
    Fut: Future<Output = Result<gokapi::ServerHistory, CommandError>>,
{
    let snapshot = state.admit_connection(&connection_revision)?;
    let history_revision = state.history_revision();
    let result = fetch_history(snapshot).await?;
    if state.replace_history_if_current(result.entries, history_revision, &connection_revision) {
        Ok(SyncResult {
            history: Some(state.snapshot_history()),
            logs_available: Some(result.logs_available),
            stale: false,
            connection_revision,
        })
    } else {
        Ok(SyncResult {
            history: None,
            logs_available: None,
            stale: true,
            connection_revision,
        })
    }
}

#[tauri::command]
pub async fn sync_history(
    state: State<'_, AppState>,
    connection_revision: String,
) -> Result<SyncResult, CommandError> {
    sync_operation(&state, connection_revision, |snapshot| async move {
        let server = gokapi::normalize_server(&snapshot.server_url)?;
        gokapi::list_history(&server, &snapshot.api_key).await
    })
    .await
}

#[tauri::command]
pub fn discard_temp(state: State<'_, AppState>, path: String) {
    let path = PathBuf::from(path);
    if state.take_temporary(&path) {
        let _ = std::fs::remove_file(path);
    }
}

#[tauri::command]
pub async fn paste_image(state: State<'_, AppState>) -> Result<Option<PickedImage>, CommandError> {
    let picked =
        tauri::async_runtime::spawn_blocking(|| -> Result<Option<PickedImage>, CommandError> {
            let mut clipboard = arboard::Clipboard::new()
                .map_err(|error| CommandError::with_detail("unsupported", error.to_string()))?;
            let image = match clipboard.get_image() {
                Ok(image) => image,
                Err(_) => return Ok(None),
            };
            let rgba = image::RgbaImage::from_raw(
                image.width as u32,
                image.height as u32,
                image.bytes.into_owned(),
            )
            .ok_or_else(|| CommandError::new("unsupported"))?;
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
            let suffix = uuid::Uuid::new_v4().simple().to_string();
            let name = format!("clipboard-{stamp}-{}.png", &suffix[..8]);
            let path = zip::temp_paste_path(&name);
            rgba.save_with_format(&path, image::ImageFormat::Png)
                .map_err(|error| CommandError::io(error.to_string()))?;
            Ok(Some(PickedImage {
                path: path.to_string_lossy().to_string(),
                name,
            }))
        })
        .await
        .map_err(|error| CommandError::io(error.to_string()))??;
    if let Some(image) = &picked {
        state.register_temporary(PathBuf::from(&image.path));
    }
    Ok(picked)
}

#[tauri::command]
pub fn open_portal(state: State<'_, AppState>, url: String) -> Result<(), CommandError> {
    let requested = gokapi::normalize_server(&url)?;
    let snapshot = state
        .active_snapshot()
        .ok_or_else(|| CommandError::new("unauthorized"))?;
    let saved = gokapi::normalize_server(&snapshot.server_url)?;
    if requested != saved {
        return Err(CommandError::new("invalid_url"));
    }
    opener::open(requested.as_str()).map_err(|error| CommandError::io(error.to_string()))
}

#[tauri::command]
pub async fn prepare_archive(
    state: State<'_, AppState>,
    paths: Vec<String>,
    name: Option<String>,
) -> Result<PickedImage, CommandError> {
    if paths.len() < 2 {
        return Err(CommandError::new("unsupported"));
    }
    let sources: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    let display_name = zip::sanitize_archive_name(name.as_deref());
    let token = CancellationToken::new();
    let (path, name) = tauri::async_runtime::spawn_blocking(move || {
        zip::zip_sources(&sources, &token, &display_name)
    })
    .await
    .map_err(|error| CommandError::io(error.to_string()))??;
    state.register_temporary(path.clone());
    Ok(PickedImage {
        path: path.to_string_lossy().to_string(),
        name,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::credentials::{CredentialStore, MemoryCredentialStore};

    fn settings(url: &str) -> Settings {
        Settings {
            server_url: url.to_string(),
            days: 5,
            downloads: 0,
            language: "en".to_string(),
            refresh_seconds: 60,
        }
    }

    #[test]
    fn rejects_duplicate_bulk_ids_before_any_request() {
        let ids = ["one".to_string(), "one".to_string()];
        let unique: HashSet<&String> = ids.iter().collect();
        assert_ne!(unique.len(), ids.len());
    }

    #[test]
    fn bulk_statuses_are_distinct() {
        assert_ne!(DeleteStatus::Deleted, DeleteStatus::AlreadyAbsent);
        assert_ne!(DeleteStatus::Failed, DeleteStatus::NotAttempted);
    }

    #[test]
    fn prepares_file_fallback_without_consentless_keyring_access() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-command-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let store: Arc<dyn crate::credentials::CredentialStore> =
            Arc::new(MemoryCredentialStore::with_keyring_unavailable());
        let state = AppState::new_with_store(directory.clone(), store);

        let error = prepare_connection(
            &state,
            settings("https://files.example.com/"),
            "key-a".to_string(),
            false,
            None,
        )
        .unwrap_err();
        assert_eq!(error.code, "keyring_unavailable");
        assert!(state.active_snapshot().is_none());

        let (snapshot, changed) = prepare_connection(
            &state,
            settings("https://files.example.com/"),
            "key-a".to_string(),
            true,
            None,
        )
        .unwrap();
        assert!(changed);
        assert_eq!(snapshot.source, KeySource::File);
        assert_eq!(snapshot.slot, 0);
        assert_eq!(snapshot.api_key, "key-a");
        assert!(!snapshot.connection_revision.is_empty());
        assert_eq!(snapshot.server_url, "https://files.example.com/");

        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn rejects_a_retry_after_the_connection_has_changed() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-command-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let store: Arc<dyn crate::credentials::CredentialStore> =
            Arc::new(MemoryCredentialStore::with_keyring_unavailable());
        let state = AppState::new_with_store(directory.clone(), store);

        let (first, _) = prepare_connection(
            &state,
            settings("https://a.example.com/"),
            "key-a".to_string(),
            true,
            None,
        )
        .unwrap();
        state
            .write_connection_manifest(&ConnectionManifest::from_snapshot(&first))
            .unwrap();
        state.publish_connection(first.clone(), true);

        let (second, _) = prepare_connection(
            &state,
            settings("https://b.example.com/"),
            "key-b".to_string(),
            true,
            Some(first.connection_revision.clone()),
        )
        .unwrap();
        state
            .write_connection_manifest(&ConnectionManifest::from_snapshot(&second))
            .unwrap();
        state.publish_connection(second, true);

        let error = prepare_connection(
            &state,
            settings("https://b.example.com/"),
            "key-b".to_string(),
            true,
            Some(first.connection_revision),
        )
        .unwrap_err();
        assert_eq!(error.code, "stale_connection");

        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn preferences_preserve_identity_and_credential() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-command-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let store: Arc<dyn crate::credentials::CredentialStore> =
            Arc::new(MemoryCredentialStore::with_keyring_unavailable());
        let state = AppState::new_with_store(directory.clone(), store);

        let (first, _) = prepare_connection(
            &state,
            settings("https://a.example.com/"),
            "key-a".to_string(),
            true,
            None,
        )
        .unwrap();
        state
            .write_connection_manifest(&ConnectionManifest::from_snapshot(&first))
            .unwrap();
        state.publish_connection(first.clone(), true);
        state.add_history_if_current(
            HistoryEntry {
                id: "one".to_string(),
                name: "one.txt".to_string(),
                url: "https://a.example.com/d?id=one".to_string(),
                time: "2026-11-28T10:00:00Z".to_string(),
                server_url: Some(first.server_url.clone()),
                connection_revision: Some(first.connection_revision.clone()),
                downloads: 0,
                last_download: None,
                expires_at: None,
            },
            &first.connection_revision,
        );

        let mut preferred = settings("https://a.example.com/");
        preferred.days = 9;
        let (updated, changed) = prepare_connection(
            &state,
            preferred,
            String::new(),
            false,
            Some(first.connection_revision.clone()),
        )
        .unwrap();
        assert!(!changed);
        assert_eq!(updated.connection_revision, first.connection_revision);
        assert_eq!(updated.source, first.source);
        assert_eq!(updated.slot, first.slot);
        assert_eq!(updated.api_key, first.api_key);
        assert_eq!(updated.settings.days, 9);
        assert_eq!(state.snapshot_history().len(), 1);

        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn key_rotation_on_the_same_url_changes_identity_and_slot() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-command-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let store: Arc<dyn crate::credentials::CredentialStore> =
            Arc::new(MemoryCredentialStore::with_keyring_unavailable());
        let state = AppState::new_with_store(directory.clone(), store);
        let url = "https://a.example.com/";

        let (first, _) =
            prepare_connection(&state, settings(url), "key-a".to_string(), true, None).unwrap();
        state
            .write_connection_manifest(&ConnectionManifest::from_snapshot(&first))
            .unwrap();
        state.publish_connection(first.clone(), true);

        let (second, changed) = prepare_connection(
            &state,
            settings(url),
            "key-b".to_string(),
            true,
            Some(first.connection_revision.clone()),
        )
        .unwrap();
        assert!(changed);
        assert_eq!(second.server_url, first.server_url);
        assert_ne!(second.connection_revision, first.connection_revision);
        assert_ne!(second.slot, first.slot);
        state
            .write_connection_manifest(&ConnectionManifest::from_snapshot(&second))
            .unwrap();
        state.publish_connection(second, true);
        assert!(state.snapshot_history().is_empty());

        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn declining_fallback_leaves_the_previous_connection_active() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-command-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let store: Arc<dyn crate::credentials::CredentialStore> =
            Arc::new(MemoryCredentialStore::with_keyring_unavailable());
        let state = AppState::new_with_store(directory.clone(), store);
        let url = "https://a.example.com/";

        let (first, _) =
            prepare_connection(&state, settings(url), "key-a".to_string(), true, None).unwrap();
        state
            .write_connection_manifest(&ConnectionManifest::from_snapshot(&first))
            .unwrap();
        state.publish_connection(first.clone(), true);
        state.add_history_if_current(
            HistoryEntry {
                id: "one".to_string(),
                name: "one.txt".to_string(),
                url: format!("{url}d?id=one"),
                time: "2026-11-28T10:00:00Z".to_string(),
                server_url: Some(first.server_url.clone()),
                connection_revision: Some(first.connection_revision.clone()),
                downloads: 0,
                last_download: None,
                expires_at: None,
            },
            &first.connection_revision,
        );

        let error = prepare_connection(
            &state,
            settings("https://b.example.com/"),
            "key-b".to_string(),
            false,
            Some(first.connection_revision.clone()),
        )
        .unwrap_err();
        assert_eq!(error.code, "keyring_unavailable");
        assert_eq!(
            state.connection_revision().as_deref(),
            Some(first.connection_revision.as_str())
        );
        assert_eq!(state.snapshot_history().len(), 1);

        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_returning_keyring_record_cannot_override_the_active_file_connection() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-command-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let store = MemoryCredentialStore::new();
        let old = StoredCredential {
            api_key: "old-key".to_string(),
            server_url: "https://a.example.com/".to_string(),
            connection_revision: "revision-old".to_string(),
        };
        let current = StoredCredential {
            api_key: "current-key".to_string(),
            server_url: "https://a.example.com/".to_string(),
            connection_revision: "revision-current".to_string(),
        };
        store.save(KeySource::Keyring, 0, &old).unwrap();
        store.save(KeySource::File, 1, &current).unwrap();
        let manifest = ConnectionManifest {
            format_version: 2,
            settings: settings("https://a.example.com/"),
            server_url: "https://a.example.com/".to_string(),
            connection_revision: "revision-current".to_string(),
            credential_source: KeySource::File,
            credential_slot: 1,
        };
        std::fs::write(
            directory.join("connection-v2.json"),
            serde_json::to_string(&manifest).unwrap(),
        )
        .unwrap();

        let state = AppState::new_with_store(
            directory.clone(),
            Arc::new(store) as Arc<dyn crate::credentials::CredentialStore>,
        );
        let active = state.active_snapshot().unwrap();
        assert_eq!(active.connection_revision, "revision-current");
        assert_eq!(active.api_key, "current-key");

        let _ = std::fs::remove_dir_all(directory);
    }

    #[tokio::test]
    async fn bulk_delete_marks_remaining_ids_not_attempted_after_a_connection_change() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-command-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let store: Arc<dyn crate::credentials::CredentialStore> =
            Arc::new(MemoryCredentialStore::with_keyring_unavailable());
        let state = AppState::new_with_store(directory.clone(), store);
        let url = "https://a.example.com/";
        let (first, _) =
            prepare_connection(&state, settings(url), "key-a".to_string(), true, None).unwrap();
        state.publish_connection(first.clone(), true);
        for id in ["deleted", "absent", "failed", "changed"] {
            state.add_history_if_current(
                HistoryEntry {
                    id: id.to_string(),
                    name: format!("{id}.txt"),
                    url: format!("{url}d?id={id}"),
                    time: "2026-11-28T10:00:00Z".to_string(),
                    server_url: Some(first.server_url.clone()),
                    connection_revision: Some(first.connection_revision.clone()),
                    downloads: 0,
                    last_download: None,
                    expires_at: None,
                },
                &first.connection_revision,
            );
        }

        let next = ConnectionSnapshot {
            settings: settings(url),
            server_url: url.to_string(),
            connection_revision: "revision-b".to_string(),
            source: KeySource::File,
            slot: 1,
            api_key: "key-b".to_string(),
        };
        let state_ref = &state;
        let result = bulk_delete_operation(
            &state,
            vec![
                "deleted".to_string(),
                "absent".to_string(),
                "failed".to_string(),
                "changed".to_string(),
            ],
            first.connection_revision.clone(),
            |_snapshot, id| {
                let next = next.clone();
                async move {
                    match id.as_str() {
                        "deleted" => Ok(DeleteOutcome::Deleted),
                        "absent" => Ok(DeleteOutcome::AlreadyAbsent),
                        "failed" => Err(CommandError::new("timeout")),
                        "changed" => {
                            state_ref.publish_connection(next, true);
                            Ok(DeleteOutcome::Deleted)
                        }
                        _ => unreachable!(),
                    }
                }
            },
        )
        .await
        .unwrap();

        assert!(result.stale);
        assert!(result.history.is_none());
        let statuses: Vec<_> = result
            .outcomes
            .iter()
            .map(|outcome| (outcome.id.as_str(), outcome.status))
            .collect();
        assert_eq!(
            statuses,
            vec![
                ("deleted", DeleteStatus::Deleted),
                ("absent", DeleteStatus::AlreadyAbsent),
                ("failed", DeleteStatus::Failed),
                ("changed", DeleteStatus::Deleted),
            ]
        );
        assert!(state.snapshot_history().is_empty());

        let _ = std::fs::remove_dir_all(directory);
    }

    #[tokio::test]
    async fn a_late_sync_result_cannot_publish_the_previous_connection() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-command-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let store: Arc<dyn crate::credentials::CredentialStore> =
            Arc::new(MemoryCredentialStore::with_keyring_unavailable());
        let state = AppState::new_with_store(directory.clone(), store);
        let url = "https://a.example.com/";
        let (first, _) =
            prepare_connection(&state, settings(url), "key-a".to_string(), true, None).unwrap();
        state.publish_connection(first.clone(), true);
        state.add_history_if_current(
            HistoryEntry {
                id: "one".to_string(),
                name: "one.txt".to_string(),
                url: format!("{url}d?id=one"),
                time: "2026-11-28T10:00:00Z".to_string(),
                server_url: Some(first.server_url.clone()),
                connection_revision: Some(first.connection_revision.clone()),
                downloads: 0,
                last_download: None,
                expires_at: None,
            },
            &first.connection_revision,
        );

        let next = ConnectionSnapshot {
            settings: settings(url),
            server_url: url.to_string(),
            connection_revision: "revision-b".to_string(),
            source: KeySource::File,
            slot: 1,
            api_key: "key-b".to_string(),
        };
        let state_ref = &state;
        let result = sync_operation(&state, first.connection_revision.clone(), |snapshot| {
            let next = next.clone();
            async move {
                state_ref.publish_connection(next, true);
                Ok(gokapi::ServerHistory {
                    entries: vec![HistoryEntry {
                        id: "late".to_string(),
                        name: "late.txt".to_string(),
                        url: format!("{url}d?id=late"),
                        time: "2026-11-28T10:00:00Z".to_string(),
                        server_url: Some(snapshot.server_url),
                        connection_revision: Some(snapshot.connection_revision),
                        downloads: 0,
                        last_download: None,
                        expires_at: None,
                    }],
                    logs_available: true,
                })
            }
        })
        .await
        .unwrap();

        assert!(result.stale);
        assert!(result.history.is_none());
        assert!(result.logs_available.is_none());
        assert!(state.snapshot_history().is_empty());

        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_late_upload_result_cannot_publish_the_previous_connection() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-command-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let store: Arc<dyn crate::credentials::CredentialStore> =
            Arc::new(MemoryCredentialStore::with_keyring_unavailable());
        let state = AppState::new_with_store(directory.clone(), store);
        let url = "https://a.example.com/";
        let (first, _) =
            prepare_connection(&state, settings(url), "key-a".to_string(), true, None).unwrap();
        state.publish_connection(first.clone(), true);

        let next = ConnectionSnapshot {
            settings: settings(url),
            server_url: url.to_string(),
            connection_revision: "revision-b".to_string(),
            source: KeySource::File,
            slot: 1,
            api_key: "key-b".to_string(),
        };
        state.publish_connection(next, true);

        let late = HistoryEntry {
            id: "late".to_string(),
            name: "late.txt".to_string(),
            url: format!("{url}d?id=late"),
            time: "2026-11-28T10:00:00Z".to_string(),
            server_url: Some(first.server_url),
            connection_revision: None,
            downloads: 0,
            last_download: None,
            expires_at: None,
        };
        let result = publish_upload_result(&state, late, first.connection_revision);
        assert!(result.stale);
        assert!(result.entry.is_none());
        assert!(state.snapshot_history().is_empty());

        let _ = std::fs::remove_dir_all(directory);
    }
}
