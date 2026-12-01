use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use futures_util::StreamExt;
use reqwest::multipart::{Form, Part};
use reqwest::Body;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::error::CommandError;
use crate::state::{ConnectionIdentity, ConnectionSnapshot, HistoryEntry};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadOptions {
    pub days: i64,
    pub downloads: i64,
    pub password: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub max_file_size_mb: i64,
    pub max_chunk_size_mb: i64,
    pub e2e: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Progress {
    id: String,
    identity: ConnectionIdentity,
    sent: u64,
    total: u64,
}

#[derive(Deserialize)]
struct ConfigInfo {
    #[serde(rename = "MaxFilesize")]
    max_file_size: i64,
    #[serde(rename = "MaxChunksize")]
    max_chunk_size: i64,
    #[serde(rename = "EndToEndEncryptionEnabled")]
    e2e: bool,
}

#[derive(Deserialize)]
struct AddResponse {
    #[serde(rename = "Result")]
    result: String,
    #[serde(rename = "FileInfo")]
    file: FileInfo,
}

#[derive(Deserialize)]
struct FileInfo {
    #[serde(rename = "Id")]
    id: String,
    #[serde(rename = "UrlDownload")]
    url_download: String,
    #[serde(rename = "UploadDate", default)]
    upload_date: i64,
    #[serde(rename = "ExpireAt", default)]
    expire_at: i64,
    #[serde(rename = "UnlimitedTime", default)]
    unlimited_time: bool,
    #[serde(rename = "DownloadCount", default)]
    download_count: i64,
}

pub fn normalize_server(input: &str) -> Result<Url, CommandError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(CommandError::new("invalid_url"));
    }
    let mut url = Url::parse(trimmed).map_err(|_| CommandError::new("invalid_url"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(CommandError::new("invalid_url"));
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(CommandError::new("invalid_url"));
    }
    let path = url.path().trim_end_matches('/');
    url.set_path(&if path.is_empty() {
        "/".to_string()
    } else {
        format!("{path}/")
    });
    Ok(url)
}

pub(crate) fn client(timeout: Duration) -> Result<reqwest::Client, CommandError> {
    reqwest::Client::builder()
        .timeout(timeout)
        // The API key is sent in the custom `apikey` header. Reqwest only
        // removes standard sensitive headers on cross-origin redirects, so a
        // redirect could forward the key to a different host. API calls must
        // use the canonical server URL instead.
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("gokapi-desktop/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| CommandError::with_detail("network", error.to_string()))
}

fn gokapi_error_code(body: &str) -> Option<i64> {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()?
        .get("ErrorCode")?
        .as_i64()
}

pub(crate) fn map_status(status: reqwest::StatusCode, body: &str) -> CommandError {
    let api_code = gokapi_error_code(body);
    let code = match status.as_u16() {
        300..=399 => "redirect",
        400 if api_code == Some(9) => "file_too_large",
        400 if api_code == Some(3) => "file_request_limits",
        401 => "unauthorized",
        403 => "forbidden",
        404 => "not_found",
        413 => "file_too_large",
        408 | 504 => "timeout",
        500..=599 => "server",
        _ => "server",
    };
    // Do not forward raw proxy/server bodies through IPC or stderr: some
    // proxies echo request metadata in error pages. Keep only bounded,
    // non-sensitive diagnostic information.
    let detail = match api_code {
        Some(api_code) => Some(format!(
            "HTTP {} (Gokapi error {api_code})",
            status.as_u16()
        )),
        None => Some(format!("HTTP {}", status.as_u16())),
    };
    CommandError {
        code: code.to_string(),
        detail,
    }
}

pub(crate) fn map_reqwest(error: reqwest::Error) -> CommandError {
    let code = if error.is_timeout() {
        "timeout"
    } else {
        "network"
    };
    CommandError::with_detail(code, error.to_string())
}

pub struct UploadRequest {
    pub server: Url,
    pub snapshot: Arc<ConnectionSnapshot>,
    pub path: PathBuf,
    pub display_name: String,
    pub options: UploadOptions,
    pub job_id: String,
    pub token: CancellationToken,
}

pub(crate) fn same_origin(base: &Url, candidate: &Url) -> bool {
    let host = |value: &Url| value.host_str().map(|host| host.to_ascii_lowercase());
    base.scheme() == candidate.scheme()
        && host(base) == host(candidate)
        && base.port_or_known_default() == candidate.port_or_known_default()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && id.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        })
}

fn header_text(value: &str) -> String {
    if value.is_ascii() {
        value.to_string()
    } else {
        format!("base64:{}", BASE64.encode(value))
    }
}

fn map_download_status(status: reqwest::StatusCode, body: &str) -> CommandError {
    let error = map_status(status, body);
    if error.code == "unauthorized" || error.code == "forbidden" {
        CommandError::new("download_permission")
    } else {
        error
    }
}

async fn finish_download(
    destination: &Path,
    response: reqwest::Response,
) -> Result<(), CommandError> {
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.map_err(map_reqwest)?;
        return Err(map_download_status(status, &body));
    }
    let parent = destination
        .parent()
        .ok_or_else(|| CommandError::new("unsupported"))?;
    if !parent.as_os_str().is_empty() && !parent.is_dir() {
        return Err(CommandError::io("destination directory does not exist"));
    }
    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| CommandError::new("unsupported"))?;
    if file_name.is_empty() || destination.is_dir() {
        return Err(CommandError::new("unsupported"));
    }
    let temporary =
        destination.with_file_name(format!(".gokapi-{}.part", uuid::Uuid::new_v4().simple()));
    let result = async {
        let mut file = tokio::fs::File::create(&temporary).await?;
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(map_reqwest)?;
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        drop(file);
        if destination.exists() {
            tokio::fs::remove_file(destination).await?;
        }
        tokio::fs::rename(&temporary, destination).await?;
        Ok(())
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&temporary).await;
    }
    result
}

pub async fn download_file_to(
    server: &Url,
    key: &str,
    id: &str,
    destination: &Path,
) -> Result<(), CommandError> {
    if !valid_id(id) {
        return Err(CommandError::new("unsupported"));
    }
    let endpoint = server
        .join(&format!("api/files/download/{id}"))
        .map_err(|_| CommandError::new("invalid_url"))?;
    let response = client(Duration::from_secs(1800))?
        .get(endpoint)
        .header("apikey", key)
        .send()
        .await
        .map_err(map_reqwest)?;
    finish_download(destination, response).await
}

pub async fn download_zip_to(
    server: &Url,
    key: &str,
    ids: &[String],
    filename: &str,
    destination: &Path,
) -> Result<(), CommandError> {
    if ids.is_empty() || !ids.iter().all(|id| valid_id(id)) {
        return Err(CommandError::new("unsupported"));
    }
    let endpoint = server
        .join("api/files/downloadzip")
        .map_err(|_| CommandError::new("invalid_url"))?;
    let response = client(Duration::from_secs(1800))?
        .get(endpoint)
        .header("apikey", key)
        .header("ids", ids.join(","))
        .header("filename", header_text(filename))
        .send()
        .await
        .map_err(map_reqwest)?;
    finish_download(destination, response).await
}

pub async fn probe(server: &Url, key: &str) -> Result<ServerInfo, CommandError> {
    let endpoint = server
        .join("api/info/config")
        .map_err(|_| CommandError::new("invalid_url"))?;
    let response = client(Duration::from_secs(20))?
        .get(endpoint)
        .header("apikey", key)
        .send()
        .await
        .map_err(map_reqwest)?;
    let status = response.status();
    let body = response.text().await.map_err(map_reqwest)?;
    if !status.is_success() {
        return Err(map_status(status, &body));
    }
    let info: ConfigInfo = serde_json::from_str(&body)?;
    Ok(ServerInfo {
        max_file_size_mb: info.max_file_size,
        max_chunk_size_mb: info.max_chunk_size,
        e2e: info.e2e,
    })
}

pub async fn upload_path(
    app: &AppHandle,
    request: UploadRequest,
) -> Result<HistoryEntry, CommandError> {
    let UploadRequest {
        server,
        snapshot,
        path,
        display_name,
        options,
        job_id,
        token,
    } = request;
    let info = probe(&server, &snapshot.api_key).await?;
    if info.e2e {
        return Err(CommandError::new("e2e_required"));
    }

    let metadata = tokio::fs::metadata(&path)
        .await
        .map_err(|error| CommandError::io(format!("{}: {error}", path.display())))?;
    let total = metadata.len();
    let limit = info.max_file_size_mb.max(0) as u64 * 1024 * 1024;
    if limit > 0 && total > limit {
        return Err(CommandError::with_detail(
            "file_too_large",
            format!("{total} > {limit}"),
        ));
    }

    let endpoint = server
        .join("api/files/add")
        .map_err(|_| CommandError::new("invalid_url"))?;
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|error| CommandError::io(format!("{}: {error}", path.display())))?;

    let sent = Arc::new(AtomicU64::new(0));
    let last_emit = Arc::new(std::sync::Mutex::new(
        Instant::now() - Duration::from_secs(1),
    ));
    let progress_app = app.clone();
    let progress_id = job_id.clone();
    let progress_identity = snapshot.identity.clone();
    let stream = tokio_util::io::ReaderStream::new(file).map(move |item| {
        if let Ok(chunk) = &item {
            let current =
                sent.fetch_add(chunk.len() as u64, Ordering::Relaxed) + chunk.len() as u64;
            let mut last = last_emit.lock().unwrap();
            if last.elapsed() >= Duration::from_millis(120) || current >= total {
                *last = Instant::now();
                let _ = progress_app.emit(
                    "upload-progress",
                    Progress {
                        id: progress_id.clone(),
                        identity: progress_identity.clone(),
                        sent: current,
                        total,
                    },
                );
            }
        }
        item
    });

    let part = Part::stream_with_length(Body::wrap_stream(stream), total)
        .file_name(display_name.clone())
        .mime_str("application/octet-stream")
        .map_err(|error| CommandError::with_detail("network", error.to_string()))?;
    let form = Form::new()
        .part("file", part)
        .text("expiryDays", options.days.to_string())
        .text("allowedDownloads", options.downloads.to_string())
        .text("password", options.password.clone());

    let request = client(Duration::from_secs(1800))?
        .post(endpoint)
        .header("apikey", &snapshot.api_key)
        .multipart(form);

    let response = tokio::select! {
        biased;
        _ = token.cancelled() => return Err(CommandError::new("cancelled")),
        result = request.send() => result.map_err(map_reqwest)?,
    };

    let status = response.status();
    let body = tokio::select! {
        biased;
        _ = token.cancelled() => return Err(CommandError::new("cancelled")),
        result = response.text() => result.map_err(map_reqwest)?,
    };
    if !status.is_success() {
        return Err(map_status(status, &body));
    }

    let parsed: AddResponse = serde_json::from_str(&body)?;
    if parsed.result != "OK" {
        let detail = match gokapi_error_code(&body) {
            Some(code) => format!("Gokapi error {code}"),
            None => "Gokapi error".to_string(),
        };
        return Err(CommandError::with_detail("server", detail));
    }
    let url =
        Url::parse(&parsed.file.url_download).map_err(|_| CommandError::new("invalid_response"))?;
    if !same_origin(&server, &url) {
        return Err(CommandError::with_detail(
            "invalid_response",
            "download URL points to another origin",
        ));
    }
    if parsed.file.id.trim().is_empty() {
        return Err(CommandError::new("invalid_response"));
    }

    Ok(HistoryEntry {
        id: parsed.file.id,
        name: display_name,
        url: url.to_string(),
        time: iso_timestamp(parsed.file.upload_date).unwrap_or_else(|| {
            chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        }),
        downloads: parsed.file.download_count,
        last_download: None,
        expires_at: expiry_timestamp(parsed.file.unlimited_time, parsed.file.expire_at),
        identity: snapshot.identity.clone(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteOutcome {
    Deleted,
    AlreadyAbsent,
}

pub async fn delete_file(server: &Url, key: &str, id: &str) -> Result<DeleteOutcome, CommandError> {
    let endpoint = server
        .join("api/files/delete")
        .map_err(|_| CommandError::new("invalid_url"))?;
    let response = client(Duration::from_secs(60))?
        .delete(endpoint)
        .header("apikey", key)
        .header("id", id)
        .send()
        .await
        .map_err(map_reqwest)?;
    let status = response.status();
    let body = response.text().await.map_err(map_reqwest)?;

    if status.as_u16() == 404 {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&body) {
            if value.get("ErrorCode").and_then(|code| code.as_i64()) == Some(5) {
                return Ok(DeleteOutcome::AlreadyAbsent);
            }
        }
        return Err(CommandError::new("not_found"));
    }
    if !status.is_success() {
        return Err(map_status(status, &body));
    }
    Ok(DeleteOutcome::Deleted)
}

#[derive(Deserialize)]
struct ListedFile {
    #[serde(rename = "Id")]
    id: String,
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "UrlDownload")]
    url: String,
    #[serde(rename = "UploadDate", default)]
    upload_date: i64,
    #[serde(rename = "ExpireAt", default)]
    expire_at: i64,
    #[serde(rename = "UnlimitedTime", default)]
    unlimited_time: bool,
    #[serde(rename = "DownloadCount", default)]
    downloads: i64,
}

#[derive(Deserialize)]
struct LogsResponse {
    #[serde(rename = "logEntries")]
    entries: String,
    #[serde(default)]
    timestamp: i64,
}

fn parse_file_list(body: &str) -> Result<Vec<ListedFile>, serde_json::Error> {
    Ok(serde_json::from_str::<Option<Vec<ListedFile>>>(body)?.unwrap_or_default())
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadEvent {
    pub id: String,
    pub name: String,
    pub ip: Option<String>,
    pub downloaded_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRequestUploadEvent {
    pub id: String,
    pub name: String,
    pub request_id: String,
    pub request_name: String,
    pub uploaded_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadPoll {
    pub events: Vec<DownloadEvent>,
    pub file_request_uploads: Vec<FileRequestUploadEvent>,
    pub cursor: i64,
}

pub struct ServerHistory {
    pub entries: Vec<HistoryEntry>,
    pub logs_available: bool,
}

fn expiry_timestamp(unlimited: bool, seconds: i64) -> Option<String> {
    if unlimited {
        None
    } else {
        iso_timestamp(seconds)
    }
}
fn iso_timestamp(seconds: i64) -> Option<String> {
    if seconds <= 0 {
        return None;
    }
    chrono::DateTime::<chrono::Utc>::from_timestamp(seconds, 0)
        .map(|date| date.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

pub async fn list_history(
    server: &Url,
    snapshot: &ConnectionSnapshot,
) -> Result<ServerHistory, CommandError> {
    let key = &snapshot.api_key;
    let endpoint = server
        .join("api/files/list")
        .map_err(|_| CommandError::new("invalid_url"))?;
    let response = client(Duration::from_secs(30))?
        .get(endpoint)
        .header("apikey", key)
        .send()
        .await
        .map_err(map_reqwest)?;
    let status = response.status();
    let body = response.text().await.map_err(map_reqwest)?;
    if !status.is_success() {
        return Err(map_status(status, &body));
    }
    let files = parse_file_list(&body)?;

    let (downloads, logs_available) = match fetch_last_downloads(server, key).await {
        Ok(map) => (map, true),
        Err(error) => {
            eprintln!(
                "gokapi logs unavailable: code={} detail={:?}",
                error.code, error.detail
            );
            (HashMap::new(), false)
        }
    };

    let mut entries = Vec::new();
    for file in files {
        let Ok(url) = Url::parse(&file.url) else {
            continue;
        };
        if !same_origin(server, &url) {
            continue;
        }
        entries.push(HistoryEntry {
            id: file.id.clone(),
            name: file.name,
            url: url.to_string(),
            time: iso_timestamp(file.upload_date).unwrap_or_else(|| {
                chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
            }),
            downloads: file.downloads,
            last_download: downloads
                .get(&file.id)
                .and_then(|seconds| iso_timestamp(*seconds)),
            expires_at: expiry_timestamp(file.unlimited_time, file.expire_at),
            identity: snapshot.identity.clone(),
        });
    }
    entries.sort_by(|left, right| right.time.cmp(&left.time));
    Ok(ServerHistory {
        entries,
        logs_available,
    })
}

async fn fetch_last_downloads(
    server: &Url,
    key: &str,
) -> Result<HashMap<String, i64>, CommandError> {
    let endpoint = server
        .join("api/logs/get")
        .map_err(|_| CommandError::new("invalid_url"))?;
    let response = client(Duration::from_secs(30))?
        .get(endpoint)
        .header("apikey", key)
        .header("timestamp", "0")
        .send()
        .await
        .map_err(map_reqwest)?;
    let status = response.status();
    let body = response.text().await.map_err(map_reqwest)?;
    if !status.is_success() {
        return Err(map_status(status, &body));
    }
    let parsed: LogsResponse = serde_json::from_str(&body)?;
    Ok(parse_last_downloads(&parsed.entries))
}

fn parse_last_downloads(logs: &str) -> HashMap<String, i64> {
    let mut result: HashMap<String, i64> = HashMap::new();
    for event in parse_download_events(logs) {
        result
            .entry(event.id)
            .and_modify(|current| *current = (*current).max(event.downloaded_at))
            .or_insert(event.downloaded_at);
    }
    result
}

fn log_timestamp(stamp: &str) -> Option<i64> {
    chrono::NaiveDateTime::parse_from_str(stamp.trim(), "%a, %d %b %Y %H:%M:%S UTC")
        .ok()
        .map(|date| date.and_utc().timestamp())
}

fn parse_download_events(logs: &str) -> Vec<DownloadEvent> {
    let mut events = Vec::new();
    for line in logs.lines() {
        let Some((stamp, rest)) = line.split_once("   [download] ") else {
            continue;
        };
        let Some(downloaded_at) = log_timestamp(stamp) else {
            continue;
        };
        let Some(position) = rest.rfind(", ID ") else {
            continue;
        };
        let tail = &rest[position + 5..];
        let Some(end) = tail.find(',') else {
            continue;
        };
        let id = tail[..end].trim();
        if id.is_empty() {
            continue;
        }
        let prefix = &rest[..position];
        let (name, ip) = match prefix.rfind(", IP ") {
            Some(ip_position) => {
                let ip = prefix[ip_position + 5..].trim();
                (
                    prefix[..ip_position].trim().to_string(),
                    (!ip.is_empty()).then(|| ip.to_string()),
                )
            }
            None => (prefix.trim().to_string(), None),
        };
        if name.is_empty() {
            continue;
        }
        events.push(DownloadEvent {
            id: id.to_string(),
            name,
            ip,
            downloaded_at,
        });
    }
    events.sort_by_key(|event| event.downloaded_at);
    events
}

/// Parses the `[upload]` log entries written when a guest uploads a file to a
/// file request. Regular API uploads are ignored.
fn parse_file_request_uploads(logs: &str) -> Vec<FileRequestUploadEvent> {
    let mut events = Vec::new();
    for line in logs.lines() {
        let Some((stamp, rest)) = line.split_once("   [upload] ") else {
            continue;
        };
        let Some(uploaded_at) = log_timestamp(stamp) else {
            continue;
        };
        let Some(marker) = rest.rfind(", uploaded to file request ") else {
            continue;
        };
        let (head, tail) = rest.split_at(marker);
        let Some(id_position) = head.rfind(", ID ") else {
            continue;
        };
        let name = head[..id_position].trim();
        let id = head[id_position + 5..].trim();
        if name.is_empty() || id.is_empty() {
            continue;
        }
        let tail = &tail[", uploaded to file request ".len()..];
        let Some((request_id, rest)) = tail.split_once(" (") else {
            continue;
        };
        let Some(owner_position) = rest.rfind("), owned by ") else {
            continue;
        };
        let request_name = rest[..owner_position].trim();
        if request_id.trim().is_empty() || request_name.is_empty() {
            continue;
        }
        events.push(FileRequestUploadEvent {
            id: id.to_string(),
            name: name.to_string(),
            request_id: request_id.trim().to_string(),
            request_name: request_name.to_string(),
            uploaded_at,
        });
    }
    events.sort_by_key(|event| event.uploaded_at);
    events
}

pub async fn fetch_download_events(
    server: &Url,
    key: &str,
    after: i64,
) -> Result<DownloadPoll, CommandError> {
    let endpoint = server
        .join("api/logs/get")
        .map_err(|_| CommandError::new("invalid_url"))?;
    let response = client(Duration::from_secs(30))?
        .get(endpoint)
        .header("apikey", key)
        .header("timestamp", after.to_string())
        .send()
        .await
        .map_err(map_reqwest)?;
    let status = response.status();
    let body = response.text().await.map_err(map_reqwest)?;
    if !status.is_success() {
        return Err(map_status(status, &body));
    }
    let parsed: LogsResponse = serde_json::from_str(&body)?;
    let (events, file_request_uploads) = if after <= 0 {
        // The first poll only establishes a cursor; historical downloads and
        // file request uploads must not trigger notifications.
        (Vec::new(), Vec::new())
    } else {
        (
            parse_download_events(&parsed.entries)
                .into_iter()
                .filter(|event| event.downloaded_at >= after)
                .collect(),
            parse_file_request_uploads(&parsed.entries)
                .into_iter()
                .filter(|event| event.uploaded_at >= after)
                .collect(),
        )
    };
    let cursor = if parsed.timestamp > 0 {
        parsed.timestamp
    } else {
        chrono::Utc::now().timestamp()
    };
    Ok(DownloadPoll {
        events,
        file_request_uploads,
        cursor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_host_without_trailing_slash() {
        let url = normalize_server("https://files.example.com").unwrap();
        assert_eq!(url.as_str(), "https://files.example.com/");
        let nested = normalize_server("https://example.com/gokapi").unwrap();
        assert_eq!(nested.as_str(), "https://example.com/gokapi/");
    }

    #[test]
    fn rejects_invalid_server_urls() {
        for value in [
            "",
            "files.example.com",
            "ftp://files.example.com",
            "https://user:secret@files.example.com",
            "https://files.example.com/?token=1",
            "https://files.example.com/#fragment",
        ] {
            assert_eq!(
                normalize_server(value).unwrap_err().code,
                "invalid_url",
                "accepted {value}"
            );
        }
    }

    #[test]
    fn accepts_only_same_origin_download_links() {
        let server = normalize_server("https://files.example.com").unwrap();
        let same = Url::parse("https://files.example.com/d?id=abc").unwrap();
        let other_host = Url::parse("https://evil.example.net/d?id=abc").unwrap();
        let other_port = Url::parse("https://files.example.com:8443/d?id=abc").unwrap();
        assert!(same_origin(&server, &same));
        assert!(!same_origin(&server, &other_host));
        assert!(!same_origin(&server, &other_port));
    }

    #[test]
    fn parses_the_last_download_for_each_file() {
        let logs =
            "Fri, 27 Nov 2026 10:00:00 UTC   [download] first.zip, ID abc123, Useragent one\n\
Sat, 28 Nov 2026 09:30:00 UTC   [download] first.zip, IP 203.0.113.7, ID abc123, Useragent two\n\
Fri, 27 Nov 2026 12:00:00 UTC   [download] second.zip, ID def456, Useragent three\n\
Fri, 27 Nov 2026 12:00:00 UTC   [upload] third.zip, ID ghi789, uploaded by someone\n";
        let parsed = parse_last_downloads(logs);
        let latest = chrono::NaiveDate::from_ymd_opt(2026, 11, 28)
            .unwrap()
            .and_hms_opt(9, 30, 0)
            .unwrap()
            .and_utc()
            .timestamp();
        let other = chrono::NaiveDate::from_ymd_opt(2026, 11, 27)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp();
        assert_eq!(parsed.get("abc123"), Some(&latest));
        assert_eq!(parsed.get("def456"), Some(&other));
        assert!(!parsed.contains_key("ghi789"));
    }

    #[test]
    fn parses_download_events_with_and_without_ip() {
        let logs = "Fri, 27 Nov 2026 10:00:00 UTC   [download] report, final.pdf, IP 203.0.113.7, ID abc123, Useragent one\n\
Sat, 28 Nov 2026 09:30:00 UTC   [download] second.zip, ID def456, Useragent two\n";
        let events = parse_download_events(logs);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].name, "report, final.pdf");
        assert_eq!(events[0].ip.as_deref(), Some("203.0.113.7"));
        assert_eq!(events[0].id, "abc123");
        assert_eq!(events[1].name, "second.zip");
        assert_eq!(events[1].ip, None);
        assert_eq!(events[1].id, "def456");
        assert!(events[0].downloaded_at < events[1].downloaded_at);
    }

    #[test]
    fn parses_file_request_upload_events() {
        let logs =
            "Fri, 27 Nov 2026 10:00:00 UTC   [upload] report, final.pdf, ID abc123, uploaded to file request frq1 (Team documents), owned by Alice (user #2) \n\
Sat, 28 Nov 2026 09:30:00 UTC   [upload] own.pdf, ID def456, uploaded by Alice (user #2)\n";
        let events = parse_file_request_uploads(logs);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].id, "abc123");
        assert_eq!(events[0].name, "report, final.pdf");
        assert_eq!(events[0].request_id, "frq1");
        assert_eq!(events[0].request_name, "Team documents");
        assert_eq!(events[0].uploaded_at, 1_795_773_600);
    }

    #[test]
    fn parses_parentheses_inside_the_file_request_name() {
        let logs = "Fri, 27 Nov 2026 10:00:00 UTC   [upload] scan.pdf, ID abc123, uploaded to file request frq1 (Contracts (2026)), owned by Alice (user #2) \n";
        let events = parse_file_request_uploads(logs);
        assert_eq!(events[0].request_name, "Contracts (2026)");
    }

    #[test]
    fn ignores_malformed_file_request_upload_entries() {
        let logs = "Fri, 27 Nov 2026 10:00:00 UTC   [upload] broken.pdf, ID abc123, uploaded by Alice (user #2)\n\
not a log line\n\
Fri, 27 Nov 2026 10:00:00 UTC   [upload] no-id.pdf, uploaded to file request frq1 (Team), owned by Alice (user #2) \n";
        assert!(parse_file_request_uploads(logs).is_empty());
    }

    #[test]
    fn treats_a_null_file_list_as_empty() {
        assert!(parse_file_list("null").unwrap().is_empty());
        assert!(parse_file_list("[]").unwrap().is_empty());
    }

    #[test]
    fn maps_gokapi_file_too_large_without_exposing_the_body() {
        let error = map_status(
            reqwest::StatusCode::BAD_REQUEST,
            r#"{"Result":"error","ErrorMessage":"secret-token-abc","ErrorCode":9}"#,
        );
        assert_eq!(error.code, "file_too_large");
        assert_eq!(error.detail.as_deref(), Some("HTTP 400 (Gokapi error 9)"));
        assert!(!error.detail.unwrap().contains("secret-token-abc"));
    }

    #[test]
    fn maps_file_request_limits_without_exposing_the_body() {
        let error = map_status(
            reqwest::StatusCode::BAD_REQUEST,
            r#"{"Result":"error","ErrorMessage":"guest-secret","ErrorCode":3}"#,
        );
        assert_eq!(error.code, "file_request_limits");
        assert_eq!(error.detail.as_deref(), Some("HTTP 400 (Gokapi error 3)"));
    }

    #[test]
    fn treats_redirects_as_errors() {
        let error = map_status(reqwest::StatusCode::FOUND, "");
        assert_eq!(error.code, "redirect");
    }

    #[test]
    fn ignores_the_expiry_of_files_without_a_time_limit() {
        assert_eq!(expiry_timestamp(true, 1_800_000_000), None);
        // Gokapi stores the upload time as ExpireAt for unlimited files, so the
        // flag must win over the timestamp.
        assert_eq!(expiry_timestamp(true, 0), None);
        assert!(expiry_timestamp(false, 1_800_000_000).is_some());
        assert_eq!(expiry_timestamp(false, 0), None);
    }

    #[test]
    fn reads_the_unlimited_time_flag_from_the_file_list() {
        let files = parse_file_list(
            r#"[{"Id":"abc123","Name":"never.zip","UrlDownload":"https://files.example.com/d?id=abc123","UploadDate":1795858200,"ExpireAt":1795858200,"UnlimitedTime":true,"DownloadCount":2}]"#,
        )
        .unwrap();
        assert_eq!(files.len(), 1);
        assert!(files[0].unlimited_time);
        assert_eq!(
            expiry_timestamp(files[0].unlimited_time, files[0].expire_at),
            None
        );
    }
}
