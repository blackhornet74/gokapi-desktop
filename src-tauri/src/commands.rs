use std::collections::HashSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tokio_util::sync::CancellationToken;

use crate::error::CommandError;
use crate::file_requests::{self, FileRequest, FileRequestDraft, FileRequestList};
use crate::gokapi::{self, DeleteOutcome, UploadOptions};
use crate::state::{
    AppState, ConnectionIdentity, ConnectionSnapshot, ConnectionView, HistoryEntry,
    HistoryRequestKind, HistorySnapshot, HistoryUpdate, Settings,
};
use crate::zip;

#[derive(Serialize)]
pub struct Bootstrap {
    #[serde(flatten)]
    connection: ConnectionView,
    version: String,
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
    #[serde(flatten)]
    result: DeleteResult,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteResult {
    history: Option<Vec<HistoryEntry>>,
    stale: bool,
    identity: ConnectionIdentity,
    history_durable: Option<bool>,
    history_revision: Option<u64>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum DeleteStatus {
    Deleted,
    AlreadyAbsent,
    Failed,
    NotAttempted,
}

#[derive(Serialize)]
struct DeleteEntryResult {
    id: String,
    status: DeleteStatus,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkDeleteResult {
    #[serde(flatten)]
    result: DeleteResult,
    outcomes: Vec<DeleteEntryResult>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    #[serde(flatten)]
    result: DeleteResult,
    logs_available: Option<bool>,
}

impl DeleteResult {
    fn from_history(identity: ConnectionIdentity, history: Option<HistorySnapshot>) -> Self {
        let (history, history_durable, history_revision) = match history {
            Some(snapshot) => (
                Some(snapshot.entries),
                Some(snapshot.durable),
                Some(snapshot.revision),
            ),
            None => (None, None, None),
        };
        Self {
            stale: history.is_none(),
            history,
            identity,
            history_durable,
            history_revision,
        }
    }
}

#[derive(Debug, Serialize)]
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
    identity: ConnectionIdentity,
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
    settings.language = if settings.language == "it" {
        "it"
    } else {
        "en"
    }
    .into();
    Ok(settings)
}

#[tauri::command]
pub fn show_main_window(app: AppHandle) {
    crate::show_main(&app);
}

#[tauri::command]
pub async fn bootstrap(app: AppHandle) -> Result<Bootstrap, CommandError> {
    let version = app.package_info().version.to_string();
    let handle = app.clone();
    let (connection, recovered) =
        tauri::async_runtime::spawn_blocking(move || handle.state::<AppState>().bootstrap())
            .await
            .map_err(|_| CommandError::new("unknown"))?;
    if recovered {
        schedule_credential_cleanup(app);
    }
    Ok(Bootstrap {
        connection,
        version,
    })
}

pub(crate) fn schedule_credential_cleanup(app: AppHandle) {
    tauri::async_runtime::spawn_blocking(move || app.state::<AppState>().cleanup_current());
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

#[tauri::command]
pub async fn save_connection(
    app: AppHandle,
    settings: Settings,
    api_key: String,
    allow_file_fallback: bool,
    expected: Option<ConnectionIdentity>,
) -> Result<SaveConnectionResult, CommandError> {
    let settings = validated(settings)?;
    let version = app.package_info().version.to_string();
    let handle = app.clone();
    let (connection, connection_changed) = tauri::async_runtime::spawn_blocking(move || {
        handle.state::<AppState>().save_connection(
            settings,
            api_key.trim(),
            allow_file_fallback,
            expected.as_ref(),
        )
    })
    .await
    .map_err(|_| CommandError::new("connection_uncertain"))??;
    schedule_credential_cleanup(app);
    Ok(SaveConnectionResult {
        view: Bootstrap {
            connection,
            version,
        },
        connection_changed,
    })
}

#[tauri::command]
pub async fn upload_file(
    app: AppHandle,
    state: State<'_, AppState>,
    job: UploadJob,
) -> Result<UploadResult, CommandError> {
    let mut cleanup = Vec::new();
    if job.temporary {
        cleanup.push(PathBuf::from(&job.path));
    }
    let outcome = async {
        if !(0..=100_000).contains(&job.options.days)
            || !(0..=100_000).contains(&job.options.downloads)
        {
            return Err(CommandError::new("unsupported"));
        }
        // Register cancellation before admission, so an already admitted job
        // can be found by a concurrent cancel request.
        let token = CancellationToken::new();
        state
            .jobs
            .lock()
            .unwrap()
            .insert(job.id.clone(), token.clone());
        let identity = job.identity;
        let state = &*state;
        let cleanup = &mut cleanup;
        let job_id = job.id.clone();
        upload_operation(state, identity, |snapshot| async move {
            let server = gokapi::normalize_server(&snapshot.identity.server_url)?;
            let path = PathBuf::from(&job.path);
            let (path, name) = if job.is_folder || path.is_dir() {
                let base = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or_else(|| CommandError::new("unsupported"))?
                    .to_owned();
                let zip_token = token.clone();
                let zip_path = tauri::async_runtime::spawn_blocking(move || {
                    zip::zip_folder(&path, &zip_token)
                })
                .await
                .map_err(|error| CommandError::io(error.to_string()))??;
                cleanup.push(zip_path.clone());
                state.register_temporary(zip_path.clone());
                (zip_path, format!("{base}.zip"))
            } else {
                (path, job.name)
            };
            gokapi::upload_path(
                &app,
                gokapi::UploadRequest {
                    server,
                    snapshot,
                    path,
                    display_name: name,
                    options: job.options,
                    job_id,
                    token,
                },
            )
            .await
        })
        .await
    }
    .await;
    state.jobs.lock().unwrap().remove(&job.id);
    for path in cleanup {
        if state.take_temporary(&path) {
            let _ = std::fs::remove_file(path);
        }
    }
    outcome
}

async fn upload_operation<F, Fut>(
    state: &AppState,
    identity: ConnectionIdentity,
    upload: F,
) -> Result<UploadResult, CommandError>
where
    F: FnOnce(Arc<ConnectionSnapshot>) -> Fut,
    Fut: Future<Output = Result<HistoryEntry, CommandError>>,
{
    let request = state.begin_history_request(&identity, HistoryRequestKind::Upload)?;
    let (entry, history) = match upload(request.snapshot()).await {
        Ok(entry) if entry.identity != identity => {
            return Err(CommandError::new("invalid_response"))
        }
        Ok(entry) => match request.finish(HistoryUpdate::Upload(entry.clone())) {
            Some(history) => (Some(entry), Some(history)),
            None => (None, None),
        },
        Err(error) if request.is_current() => return Err(error),
        Err(_) => (None, None),
    };
    Ok(UploadResult {
        entry,
        result: DeleteResult::from_history(identity, history),
    })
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
    identity: ConnectionIdentity,
) -> Result<DeleteResult, CommandError> {
    delete_operation(&state, id, identity, |snapshot, id| async move {
        let server = gokapi::normalize_server(&snapshot.identity.server_url)?;
        gokapi::delete_file(&server, &snapshot.api_key, &id).await
    })
    .await
}

async fn delete_operation<F, Fut>(
    state: &AppState,
    id: String,
    identity: ConnectionIdentity,
    delete: F,
) -> Result<DeleteResult, CommandError>
where
    F: FnOnce(Arc<ConnectionSnapshot>, String) -> Fut,
    Fut: Future<Output = Result<DeleteOutcome, CommandError>>,
{
    let ids = [id];
    let request = state.begin_history_request(&identity, HistoryRequestKind::Delete(&ids))?;
    let history = match delete(request.snapshot(), ids[0].clone()).await {
        Ok(_) => request.finish(HistoryUpdate::Delete {
            confirmed: &ids,
            uncertain: false,
        }),
        Err(error) if request.is_current() => return Err(error),
        Err(_) => None,
    };
    Ok(DeleteResult::from_history(identity, history))
}

async fn bulk_delete_operation<F, Fut>(
    state: &AppState,
    ids: Vec<String>,
    identity: ConnectionIdentity,
    delete_one: F,
) -> Result<BulkDeleteResult, CommandError>
where
    F: Fn(Arc<ConnectionSnapshot>, String) -> Fut,
    Fut: Future<Output = Result<DeleteOutcome, CommandError>>,
{
    let unique: HashSet<_> = ids.iter().collect();
    if unique.len() != ids.len() {
        return Err(CommandError::new("unsupported"));
    }
    let request = state.begin_history_request(&identity, HistoryRequestKind::Delete(&ids))?;
    let mut confirmed = Vec::new();
    let mut outcomes = Vec::new();
    for id in ids {
        let status = if !request.can_delete(&id) {
            DeleteStatus::NotAttempted
        } else {
            match delete_one(request.snapshot(), id.clone()).await {
                Ok(DeleteOutcome::Deleted) => {
                    confirmed.push(id.clone());
                    DeleteStatus::Deleted
                }
                Ok(DeleteOutcome::AlreadyAbsent) => {
                    confirmed.push(id.clone());
                    DeleteStatus::AlreadyAbsent
                }
                Err(_) => DeleteStatus::Failed,
            }
        };
        outcomes.push(DeleteEntryResult { id, status });
    }
    let uncertain = outcomes
        .iter()
        .any(|entry| entry.status == DeleteStatus::Failed);
    let history = request.finish(HistoryUpdate::Delete {
        confirmed: &confirmed,
        uncertain,
    });
    Ok(BulkDeleteResult {
        result: DeleteResult::from_history(identity, history),
        outcomes,
    })
}

#[tauri::command]
pub async fn delete_remote_many(
    state: State<'_, AppState>,
    ids: Vec<String>,
    identity: ConnectionIdentity,
) -> Result<BulkDeleteResult, CommandError> {
    bulk_delete_operation(&state, ids, identity, |snapshot, id| async move {
        let server = gokapi::normalize_server(&snapshot.identity.server_url)?;
        gokapi::delete_file(&server, &snapshot.api_key, &id).await
    })
    .await
}

async fn sync_operation<F, Fut>(
    state: &AppState,
    identity: ConnectionIdentity,
    fetch_history: F,
) -> Result<SyncResult, CommandError>
where
    F: FnOnce(Arc<ConnectionSnapshot>) -> Fut,
    Fut: Future<Output = Result<gokapi::ServerHistory, CommandError>>,
{
    let request = state.begin_history_request(&identity, HistoryRequestKind::Refresh)?;
    let (history, logs_available) = match fetch_history(request.snapshot()).await {
        Ok(result) => {
            let history = request.finish(HistoryUpdate::Refresh(result.entries));
            let logs = history.as_ref().map(|_| result.logs_available);
            (history, logs)
        }
        Err(error) if request.is_current() => return Err(error),
        Err(_) => (None, None),
    };
    Ok(SyncResult {
        result: DeleteResult::from_history(identity, history),
        logs_available,
    })
}

#[tauri::command]
pub async fn sync_history(
    state: State<'_, AppState>,
    identity: ConnectionIdentity,
) -> Result<SyncResult, CommandError> {
    sync_operation(&state, identity, |snapshot| async move {
        let server = gokapi::normalize_server(&snapshot.identity.server_url)?;
        gokapi::list_history(&server, &snapshot).await
    })
    .await
}

#[tauri::command]
pub async fn poll_downloads(
    state: State<'_, AppState>,
    identity: ConnectionIdentity,
    after: i64,
) -> Result<gokapi::DownloadPoll, CommandError> {
    let snapshot = state.current_snapshot(&identity)?;
    let server = gokapi::normalize_server(&snapshot.identity.server_url)?;
    gokapi::fetch_download_events(&server, &snapshot.api_key, after.max(0)).await
}

#[tauri::command]
pub async fn list_file_requests(
    state: State<'_, AppState>,
    identity: ConnectionIdentity,
) -> Result<FileRequestList, CommandError> {
    let snapshot = state.current_snapshot(&identity)?;
    let server = gokapi::normalize_server(&snapshot.identity.server_url)?;
    file_requests::list(&server, &snapshot.api_key).await
}

#[tauri::command]
pub async fn save_file_request(
    state: State<'_, AppState>,
    identity: ConnectionIdentity,
    request: FileRequestDraft,
) -> Result<FileRequest, CommandError> {
    let snapshot = state.current_snapshot(&identity)?;
    let server = gokapi::normalize_server(&snapshot.identity.server_url)?;
    file_requests::save(&server, &snapshot.api_key, request).await
}

#[tauri::command]
pub async fn delete_file_request(
    state: State<'_, AppState>,
    identity: ConnectionIdentity,
    id: String,
) -> Result<(), CommandError> {
    let snapshot = state.current_snapshot(&identity)?;
    let server = gokapi::normalize_server(&snapshot.identity.server_url)?;
    file_requests::delete(&server, &snapshot.api_key, &id).await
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

const MAX_PASTED_TEXT: usize = 5 * 1024 * 1024;

#[tauri::command]
pub async fn paste_text(state: State<'_, AppState>) -> Result<Option<PickedImage>, CommandError> {
    let picked =
        tauri::async_runtime::spawn_blocking(|| -> Result<Option<PickedImage>, CommandError> {
            let mut clipboard = arboard::Clipboard::new()
                .map_err(|error| CommandError::with_detail("unsupported", error.to_string()))?;
            let text = match clipboard.get_text() {
                Ok(text) => text,
                Err(_) => return Ok(None),
            };
            write_pasted_text(&text)
        })
        .await
        .map_err(|error| CommandError::io(error.to_string()))??;
    if let Some(text) = &picked {
        state.register_temporary(PathBuf::from(&text.path));
    }
    Ok(picked)
}

fn write_pasted_text(text: &str) -> Result<Option<PickedImage>, CommandError> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    if text.len() > MAX_PASTED_TEXT {
        return Err(CommandError::new("clipboard_too_large"));
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    let name = format!("clipboard-{stamp}-{}.txt", &suffix[..8]);
    let path = zip::temp_paste_path(&name);
    std::fs::write(&path, text).map_err(|error| CommandError::io(error.to_string()))?;
    Ok(Some(PickedImage {
        path: path.to_string_lossy().to_string(),
        name,
    }))
}

#[tauri::command]
pub fn open_portal(state: State<'_, AppState>, url: String) -> Result<(), CommandError> {
    let requested = gokapi::normalize_server(&url)?;
    let view = state.view();
    if !view.key_present {
        return Err(CommandError::new("unauthorized"));
    }
    if requested.as_str() != view.settings.server_url {
        return Err(CommandError::new("invalid_url"));
    }
    opener::open(requested.as_str()).map_err(|error| CommandError::io(error.to_string()))
}

#[tauri::command]
pub fn open_public_url(state: State<'_, AppState>, url: String) -> Result<(), CommandError> {
    let view = state.view();
    if !view.key_present {
        return Err(CommandError::new("unauthorized"));
    }
    let server = gokapi::normalize_server(&view.settings.server_url)?;
    let requested = url::Url::parse(&url).map_err(|_| CommandError::new("invalid_url"))?;
    if !gokapi::same_origin(&server, &requested) {
        return Err(CommandError::new("invalid_url"));
    }
    let expected = server
        .join("publicUpload")
        .map_err(|_| CommandError::new("invalid_url"))?;
    if requested.path() != expected.path() || requested.fragment().is_some() {
        return Err(CommandError::new("invalid_url"));
    }
    let mut has_id = false;
    let mut has_key = false;
    for (name, value) in requested.query_pairs() {
        if name == "id" && !value.trim().is_empty() {
            has_id = true;
        }
        if name == "key" && !value.trim().is_empty() {
            has_key = true;
        }
    }
    if !has_id || !has_key {
        return Err(CommandError::new("invalid_url"));
    }
    // The URL contains the file-request upload key; keep opener diagnostics
    // free of the URL.
    opener::open(requested.as_str()).map_err(|_| CommandError::new("io"))
}

#[tauri::command]
pub async fn download_file(
    state: State<'_, AppState>,
    identity: ConnectionIdentity,
    id: String,
    destination: String,
) -> Result<(), CommandError> {
    let snapshot = state.current_snapshot(&identity)?;
    let server = gokapi::normalize_server(&snapshot.identity.server_url)?;
    gokapi::download_file_to(&server, &snapshot.api_key, &id, Path::new(&destination)).await
}

#[tauri::command]
pub async fn download_files(
    state: State<'_, AppState>,
    identity: ConnectionIdentity,
    ids: Vec<String>,
    name: String,
    destination: String,
) -> Result<(), CommandError> {
    let snapshot = state.current_snapshot(&identity)?;
    let server = gokapi::normalize_server(&snapshot.identity.server_url)?;
    let filename = zip::sanitize_archive_name(Some(&name));
    gokapi::download_zip_to(
        &server,
        &snapshot.api_key,
        &ids,
        &filename,
        Path::new(&destination),
    )
    .await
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
    use super::*;
    use crate::state::tests::{activate, identity, row, settings, Sandbox};
    use std::sync::{Barrier, Mutex};
    use tokio::sync::oneshot;

    const URL_A: &str = "https://example.invalid/first/";
    const URL_B: &str = "https://example.invalid/second/";
    const KEY_A: &str = "fixture-a";
    const KEY_B: &str = "fixture-b";

    fn assert_snapshot(snapshot: &ConnectionSnapshot, expected: &ConnectionIdentity, key: &str) {
        assert_eq!(&snapshot.identity, expected);
        assert!(snapshot.api_key == key, "incorrect credential association");
    }

    #[tokio::test]
    async fn switch_while_bootstrap_sync_upload_and_delete_span_the_commit() {
        for new_url in [URL_A, URL_B] {
            let dir = Sandbox::new();
            let store = dir.store();
            let state = Arc::new(AppState::new_with_store(dir.0.clone(), store.clone()));
            let a = activate(&state, settings(URL_A), KEY_A, false, None);
            let previous_row = row(&a, "same-id");
            state.add_history(previous_row.clone()).unwrap();

            let preparation = Arc::new((Barrier::new(2), Barrier::new(2)));
            *store.preparation.lock().unwrap() = Some(preparation.clone());
            {
                let state = Arc::clone(&state);
                let expected = a.clone();
                let save = std::thread::spawn({
                    let state = Arc::clone(&state);
                    move || {
                        state
                            .save_connection(settings(new_url), KEY_B, false, Some(&expected))
                            .unwrap()
                    }
                });
                preparation.0.wait();
                let before = state.view();
                let disk_before = dir.open().view();
                // Release the writer even if an assertion below fails.
                let sync = oneshot::channel();
                let upload = oneshot::channel();
                let delete = oneshot::channel();
                let expected = &a;
                let original = &previous_row;
                let mut list =
                    std::pin::pin!(sync_operation(&state, a.clone(), |snapshot| async move {
                        sync.1.await.unwrap();
                        assert_snapshot(&snapshot, expected, KEY_A);
                        Ok(gokapi::ServerHistory {
                            entries: vec![],
                            logs_available: false,
                        })
                    }));
                let mut put =
                    std::pin::pin!(upload_operation(&state, a.clone(), |snapshot| async move {
                        upload.1.await.unwrap();
                        assert_snapshot(&snapshot, expected, KEY_A);
                        Ok(original.clone())
                    }));
                let mut remove = std::pin::pin!(delete_operation(
                    &state,
                    previous_row.id.clone(),
                    a.clone(),
                    |snapshot, id| async move {
                        delete.1.await.unwrap();
                        assert_snapshot(&snapshot, expected, KEY_A);
                        assert_eq!(id, original.id);
                        Err(CommandError::new("timeout"))
                    }
                ));
                let admitted = [
                    futures_util::poll!(&mut list).is_pending(),
                    futures_util::poll!(&mut put).is_pending(),
                    futures_util::poll!(&mut remove).is_pending(),
                ];
                preparation.1.wait();
                let (after, changed) = save.join().unwrap();
                assert_eq!(admitted, [true; 3]);
                assert_eq!(identity(&before), a);
                assert_eq!(before.history, vec![previous_row.clone()]);
                assert_eq!(identity(&disk_before), a);
                assert!(changed && after.history.is_empty());
                let b = identity(&after);
                assert_ne!(a, b);
                assert_eq!(b.server_url, new_url);
                assert_snapshot(&state.admit(&b, None).unwrap().0, &b, KEY_B);
                let late_saver = state.save_connection(settings(URL_B), KEY_A, true, Some(&a));
                assert!(matches!(late_saver, Err(error) if error.code == "stale_connection"));
                let b_row = row(&b, "same-id");
                state.add_history(b_row.clone()).unwrap();
                sync.0.send(()).unwrap();
                upload.0.send(()).unwrap();
                delete.0.send(()).unwrap();
                assert!(
                    matches!(futures_util::poll!(&mut list), std::task::Poll::Ready(Ok(result))
                    if result.result.stale && result.result.history.is_none() && result.result.identity == a)
                );
                assert!(
                    matches!(futures_util::poll!(&mut put), std::task::Poll::Ready(Ok(result))
                    if result.result.stale && result.entry.is_none() && result.result.identity == a)
                );
                assert!(
                    matches!(futures_util::poll!(&mut remove), std::task::Poll::Ready(Ok(result))
                    if result.stale && result.history.is_none() && result.identity == a)
                );
                assert_eq!(state.view().history, vec![b_row.clone()]);
                assert_eq!(dir.open().view().history, vec![b_row]);
            }
        }
    }

    #[tokio::test]
    async fn rejects_unknown_ids_duplicate_ids_and_wrong_url_before_http() {
        let dir = Sandbox::new();
        let state = dir.open();
        let a = activate(&state, settings(URL_A), KEY_A, true, None);
        state.add_history(row(&a, "known")).unwrap();
        let mut wrong_base = a.clone();
        wrong_base.server_url = URL_B.into();
        for (ids, intent, code) in [
            (vec!["missing".into()], a.clone(), "stale_profile"),
            (
                vec!["known".into(), "known".into()],
                a.clone(),
                "unsupported",
            ),
            (vec!["known".into()], wrong_base, "stale_connection"),
        ] {
            let result = bulk_delete_operation(&state, ids, intent, |_, _| async {
                panic!("must not invoke transport")
            })
            .await;
            assert!(matches!(result, Err(error) if error.code == code));
        }
    }

    #[tokio::test]
    async fn bulk_has_four_outcomes_but_makes_only_three_calls() {
        let dir = Sandbox::new();
        let state = dir.open();
        let a = activate(&state, settings(URL_A), KEY_A, true, None);
        let ids: Vec<_> = ["one", "two", "three", "four"].map(String::from).into();
        for id in &ids {
            state.add_history(row(&a, id)).unwrap();
        }
        let calls = Mutex::new(Vec::new());
        let result = bulk_delete_operation(&state, ids.clone(), a.clone(), |snapshot, id| {
            let (state, a, calls) = (&state, &a, &calls);
            async move {
                assert_snapshot(&snapshot, a, KEY_A);
                calls.lock().unwrap().push(id.clone());
                match id.as_str() {
                    "one" => Ok(DeleteOutcome::Deleted),
                    "two" => Ok(DeleteOutcome::AlreadyAbsent),
                    "three" => {
                        let b = activate(state, settings(URL_A), KEY_B, true, Some(a));
                        state.add_history(row(&b, "one")).unwrap();
                        Err(CommandError::new("timeout"))
                    }
                    _ => panic!("must not send the fourth request"),
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(calls.into_inner().unwrap(), ids[..3]);
        assert_eq!(
            result
                .outcomes
                .iter()
                .map(|row| &row.status)
                .collect::<Vec<_>>(),
            [
                &DeleteStatus::Deleted,
                &DeleteStatus::AlreadyAbsent,
                &DeleteStatus::Failed,
                &DeleteStatus::NotAttempted,
            ]
        );
        assert!(result.result.stale && result.result.history.is_none());
        assert_eq!(dir.open().view().history[0].id, "one");
        let rejected = bulk_delete_operation(&state, ids, a, |_, _| async {
            panic!("a stale selection must make zero requests")
        })
        .await;
        assert!(matches!(rejected, Err(error) if error.code == "stale_connection"));
    }

    #[tokio::test]
    async fn same_connection_http_list_cannot_undo_upload_or_delete() {
        for upload in [true, false] {
            let dir = Sandbox::new();
            let state = dir.open();
            let a = activate(&state, settings(URL_A), KEY_A, true, None);
            let entry = row(&a, "file-id");
            if !upload {
                state.add_history(entry.clone()).unwrap();
            }
            let original = state.view().history;
            let (release, wait) = oneshot::channel();
            let mut sync = std::pin::pin!(sync_operation(&state, a.clone(), |_| async {
                wait.await.unwrap();
                Ok(gokapi::ServerHistory {
                    entries: original,
                    logs_available: true,
                })
            }));
            assert!(futures_util::poll!(&mut sync).is_pending());
            if upload {
                let result = upload_operation(&state, a.clone(), |_| async { Ok(entry.clone()) })
                    .await
                    .unwrap();
                assert!(result.entry.is_some());
            } else {
                let result = delete_operation(&state, entry.id.clone(), a.clone(), |_, _| async {
                    Ok(DeleteOutcome::Deleted)
                })
                .await
                .unwrap();
                assert!(result.history.unwrap().is_empty());
            }
            release.send(()).unwrap();
            assert!(sync.await.unwrap().result.stale);
            let current = if upload { vec![entry] } else { vec![] };
            let fresh = sync_operation(&state, a.clone(), |_| async {
                Ok(gokapi::ServerHistory {
                    entries: current.clone(),
                    logs_available: true,
                })
            })
            .await
            .unwrap();
            assert_eq!(fresh.result.history.unwrap(), current);
            assert_eq!(dir.open().view().history, current);
        }
    }

    #[tokio::test]
    async fn refresh_cannot_restore_restart_trust_while_a_delete_is_pending() {
        let dir = Sandbox::new();
        let state = dir.open();
        let a = activate(&state, settings(URL_A), KEY_A, true, None);
        let deleted = row(&a, "removed");
        let current = row(&a, "current");
        state.add_history(deleted.clone()).unwrap();
        state.add_history(current.clone()).unwrap();
        let ids = [deleted.id.clone()];
        assert!(dir.open().admit(&a, Some(&ids)).is_ok());

        let (release, wait) = oneshot::channel();
        let mut delete = std::pin::pin!(delete_operation(
            &state,
            deleted.id.clone(),
            a.clone(),
            |_, _| async {
                wait.await.unwrap();
                Ok(DeleteOutcome::Deleted)
            },
        ));
        assert!(futures_util::poll!(&mut delete).is_pending());
        assert!(dir.open().admit(&a, Some(&ids)).is_err());
        let sync = sync_operation(&state, a.clone(), |_| async {
            Ok(gokapi::ServerHistory {
                entries: vec![deleted.clone(), current.clone()],
                logs_available: true,
            })
        })
        .await
        .unwrap();
        assert!(!sync.result.stale);
        assert!(dir.open().admit(&a, Some(&ids)).is_err());

        release.send(()).unwrap();
        let result = delete.await.unwrap();
        assert_eq!(result.history.unwrap(), vec![current.clone()]);
        assert_eq!(result.history_durable, Some(true));
        let reopened = dir.open();
        assert!(reopened.admit(&a, Some(&ids)).is_err());
        assert!(reopened.admit(&a, Some(&[current.id])).is_ok());
    }

    #[tokio::test]
    async fn an_unavailable_refresh_keeps_a_previously_verified_offline_cache() {
        let dir = Sandbox::new();
        let state = dir.open();
        let a = activate(&state, settings(URL_A), KEY_A, true, None);
        let entry = row(&a, "offline");
        state.add_history(entry.clone()).unwrap();
        let result = sync_operation(&state, a.clone(), |_| async {
            Err(CommandError::new("forbidden"))
        })
        .await;
        assert!(matches!(result, Err(error) if error.code == "forbidden"));
        let reopened = dir.open();
        assert_eq!(reopened.view().history, vec![entry.clone()]);
        assert!(reopened.admit(&a, Some(&[entry.id])).is_ok());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn delete_never_reaches_transport_if_a_valid_checkpoint_cannot_be_revoked() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = Sandbox::new();
        let state = dir.open();
        let a = activate(&state, settings(URL_A), KEY_A, true, None);
        let entry = row(&a, "locked-checkpoint");
        state.add_history(entry.clone()).unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(dir.0.join("history-v2.checkpoint.json"))
            .unwrap();
        let result = delete_operation(&state, entry.id.clone(), a.clone(), |_, _| async {
            panic!("cannot safely call transport before revoking restart trust")
        })
        .await;
        assert!(matches!(result, Err(error) if error.code == "io"));
        drop(held);
        assert_eq!(dir.open().view().history, vec![entry.clone()]);
        assert!(dir.open().admit(&a, Some(&[entry.id])).is_ok());
    }

    #[test]
    fn pasted_text_is_written_as_a_temporary_text_file() {
        let picked = write_pasted_text("hello from the clipboard")
            .unwrap()
            .unwrap();
        assert!(picked.name.ends_with(".txt"));
        assert_eq!(
            std::fs::read_to_string(&picked.path).unwrap(),
            "hello from the clipboard"
        );
        let _ = std::fs::remove_file(&picked.path);
    }

    #[test]
    fn pasted_text_rejects_empty_and_oversized_content() {
        assert!(write_pasted_text(" \n\t ").unwrap().is_none());
        let oversized = "x".repeat(MAX_PASTED_TEXT + 1);
        let error = write_pasted_text(&oversized).unwrap_err();
        assert_eq!(error.code, "clipboard_too_large");
    }
}
