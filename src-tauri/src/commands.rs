use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tokio_util::sync::CancellationToken;

use crate::credentials;
use crate::error::CommandError;
use crate::gokapi::{self, UploadOptions};
use crate::state::{AppState, HistoryEntry, Settings};
use crate::zip;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    settings: Settings,
    key_present: bool,
    key_source: Option<&'static str>,
    history: Vec<HistoryEntry>,
    version: String,
    connection_revision: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveConnectionResult {
    connection_changed: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadResult {
    entry: HistoryEntry,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedImage {
    path: String,
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkDeleteResult {
    history: Vec<HistoryEntry>,
    failed: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    history: Vec<HistoryEntry>,
    logs_available: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadJob {
    id: String,
    path: String,
    name: String,
    is_folder: bool,
    temporary: bool,
    server_url: String,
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

fn ensure_server(configured: &str, expected: &str) -> Result<(), CommandError> {
    if gokapi::normalize_server(configured)? != gokapi::normalize_server(expected)? {
        return Err(CommandError::new("stale_profile"));
    }
    Ok(())
}

#[tauri::command]
pub fn bootstrap(app: AppHandle, state: State<'_, AppState>) -> Bootstrap {
    let (key_present, key_source) = credentials::status(&state);
    Bootstrap {
        settings: state.snapshot_settings(),
        key_present,
        key_source: key_source.map(|source| source.as_str()),
        history: state.snapshot_history(),
        version: app.package_info().version.to_string(),
        connection_revision: state.connection_revision(),
    }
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

async fn save_key(
    state: &AppState,
    key: &str,
    allow_file_fallback: bool,
) -> Result<(), CommandError> {
    let key = key.to_string();
    let key_for_blocking = key.clone();
    let saved =
        tauri::async_runtime::spawn_blocking(move || credentials::save_keyring(&key_for_blocking))
            .await
            .map_err(|error| CommandError::io(error.to_string()))?;
    match saved {
        Ok(()) => {
            if let Err(error) = credentials::delete_file(state) {
                eprintln!("could not remove the fallback API key file: {error}");
            }
            Ok(())
        }
        Err(_detail) if allow_file_fallback => {
            credentials::delete_keyring()
                .map_err(|error| CommandError::with_detail("keyring_unavailable", error))?;
            credentials::save_file(state, &key).map_err(|error| CommandError::io(error.to_string()))
        }
        Err(detail) => Err(CommandError::with_detail("keyring_unavailable", detail)),
    }
}

async fn restore_key(
    state: &AppState,
    previous_key: Option<String>,
    previous_source: Option<credentials::KeySource>,
) -> Result<(), CommandError> {
    match previous_key {
        Some(key) if previous_source == Some(credentials::KeySource::File) => {
            credentials::save_file(state, &key)
                .map_err(|error| CommandError::io(error.to_string()))?;
            if let Err(error) = credentials::delete_keyring() {
                eprintln!("could not remove the keyring entry during rollback: {error}");
            }
            Ok(())
        }
        Some(key) => {
            let key_for_blocking = key;
            let saved = tauri::async_runtime::spawn_blocking(move || {
                credentials::save_keyring(&key_for_blocking)
            })
            .await
            .map_err(|error| CommandError::io(error.to_string()))?;
            saved.map_err(|error| CommandError::with_detail("keyring_unavailable", error))?;
            if let Err(error) = credentials::delete_file(state) {
                eprintln!("could not remove the fallback API key file: {error}");
            }
            Ok(())
        }
        None => {
            if let Err(error) = credentials::delete_file(state) {
                eprintln!("could not remove the fallback API key file: {error}");
            }
            if let Err(error) = credentials::delete_keyring() {
                eprintln!("could not remove the keyring entry during rollback: {error}");
            }
            Ok(())
        }
    }
}

fn persist_settings(
    state: &AppState,
    next: &Settings,
    previous: &Settings,
) -> Result<(), CommandError> {
    {
        let mut current = state.settings.lock().unwrap();
        *current = next.clone();
    }
    if let Err(error) = state.save_settings() {
        let mut current = state.settings.lock().unwrap();
        *current = previous.clone();
        return Err(CommandError::io(error.to_string()));
    }
    Ok(())
}

#[tauri::command]
pub async fn save_connection(
    state: State<'_, AppState>,
    settings: Settings,
    api_key: String,
    allow_file_fallback: bool,
) -> Result<SaveConnectionResult, CommandError> {
    let _transaction = state.connection_lock.lock().await;
    let mut next = validated(settings)?;
    let previous = state.snapshot_settings();
    let new_key = api_key.trim().to_string();
    let has_new_key = !new_key.is_empty();
    let previous_key = credentials::load(&state);
    let previous_source = credentials::status(&state).1;

    if previous.server_url != next.server_url && !has_new_key {
        return Err(CommandError::new("key_required"));
    }
    if previous_key.is_none() && !has_new_key {
        return Err(CommandError::new("key_required"));
    }

    let connection_changed = previous.server_url != next.server_url || has_new_key;
    next.connection_revision = if connection_changed {
        previous.connection_revision.saturating_add(1)
    } else {
        previous.connection_revision
    };
    next.history_schema = previous.history_schema;
    if has_new_key {
        save_key(&state, &new_key, allow_file_fallback).await?;
    }

    if let Err(error) = persist_settings(&state, &next, &previous) {
        if has_new_key {
            restore_key(&state, previous_key, previous_source).await?;
        }
        return Err(error);
    }

    if connection_changed {
        state.activate_connection(next.connection_revision);
    }
    Ok(SaveConnectionResult { connection_changed })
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
    let settings = state.snapshot_settings();
    ensure_server(&settings.server_url, &job.server_url)?;
    let server = gokapi::normalize_server(&settings.server_url)?;
    let key = credentials::load(&state).ok_or_else(|| CommandError::new("unauthorized"))?;
    let connection_server = server.to_string();
    let connection_revision = state.connection_revision();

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

    let mut entry = outcome?;
    entry.connection_revision = Some(connection_revision);
    if !state.add_history_if_current(entry.clone(), connection_revision, &connection_server) {
        return Err(CommandError::new("stale_connection"));
    }
    Ok(UploadResult { entry })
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
    server_url: String,
) -> Result<Vec<HistoryEntry>, CommandError> {
    let settings = state.snapshot_settings();
    ensure_server(&settings.server_url, &server_url)?;
    let server = gokapi::normalize_server(&settings.server_url)?;
    let key = credentials::load(&state).ok_or_else(|| CommandError::new("unauthorized"))?;
    let revision = state.connection_revision();
    if !state.contains_current_entries(std::slice::from_ref(&id), revision, server.as_str()) {
        return Err(CommandError::new("stale_profile"));
    }
    gokapi::delete_file(&server, &key, &id).await?;
    Ok(state
        .remove_history_if_current(&[id], revision, server.as_str())
        .unwrap_or_else(|| state.snapshot_history()))
}

#[tauri::command]
pub async fn delete_remote_many(
    state: State<'_, AppState>,
    ids: Vec<String>,
    server_url: String,
) -> Result<BulkDeleteResult, CommandError> {
    let settings = state.snapshot_settings();
    ensure_server(&settings.server_url, &server_url)?;
    let server = gokapi::normalize_server(&settings.server_url)?;
    let key = credentials::load(&state).ok_or_else(|| CommandError::new("unauthorized"))?;
    let revision = state.connection_revision();
    if !state.contains_current_entries(&ids, revision, server.as_str()) {
        return Err(CommandError::new("stale_profile"));
    }
    let names: std::collections::HashMap<String, String> = state
        .snapshot_history()
        .into_iter()
        .map(|entry| (entry.id, entry.name))
        .collect();

    let mut deleted = Vec::new();
    let mut failed = Vec::new();
    for id in &ids {
        if state.connection_revision() != revision {
            break;
        }
        match gokapi::delete_file(&server, &key, id).await {
            Ok(()) => deleted.push(id.clone()),
            Err(_) => failed.push(names.get(id).cloned().unwrap_or_else(|| id.clone())),
        }
    }

    let history = state
        .remove_history_if_current(&deleted, revision, server.as_str())
        .unwrap_or_else(|| state.snapshot_history());
    Ok(BulkDeleteResult { history, failed })
}

#[tauri::command]
pub async fn sync_history(state: State<'_, AppState>) -> Result<SyncResult, CommandError> {
    let settings = state.snapshot_settings();
    let server = gokapi::normalize_server(&settings.server_url)?;
    let key = credentials::load(&state).ok_or_else(|| CommandError::new("unauthorized"))?;
    let history_revision = state.history_revision();
    let connection_revision = state.connection_revision();
    let result = gokapi::list_history(&server, &key).await?;
    let mut entries = result.entries;
    for entry in &mut entries {
        entry.connection_revision = Some(connection_revision);
    }
    let history = if state.replace_history_if_unchanged(
        entries.clone(),
        history_revision,
        connection_revision,
    ) {
        entries
    } else {
        state.snapshot_history()
    };
    Ok(SyncResult {
        history,
        logs_available: result.logs_available,
    })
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
    let settings = state.snapshot_settings();
    let saved = gokapi::normalize_server(&settings.server_url)?;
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
    use super::*;

    #[test]
    fn rejects_a_mutation_for_a_stale_profile() {
        assert!(ensure_server("https://files.example.com", "https://files.example.com/").is_ok());
        let error =
            ensure_server("https://files.example.com", "https://other.example.com").unwrap_err();
        assert_eq!(error.code, "stale_profile");
    }

    #[test]
    fn restores_settings_when_the_write_fails() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-settings-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let blocked = directory.join("not-a-directory");
        std::fs::write(&blocked, b"x").unwrap();
        let state = AppState::new(blocked);
        let previous = state.snapshot_settings();
        let mut next = previous.clone();
        next.days = 7;

        assert!(persist_settings(&state, &next, &previous).is_err());
        assert_eq!(state.snapshot_settings().days, previous.days);

        let _ = std::fs::remove_dir_all(directory);
    }
}
