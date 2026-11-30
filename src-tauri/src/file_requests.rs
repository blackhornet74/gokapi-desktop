use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::CommandError;
use crate::gokapi::{client, map_reqwest, map_status};

const MAX_NAME: usize = 200;
const MAX_NOTES: usize = 2000;
const MAX_LIMIT: i64 = 100_000;

#[derive(Default, Deserialize)]
struct ApiFileRequest {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    expiry: i64,
    #[serde(default)]
    maxfiles: i64,
    #[serde(default)]
    maxsize: i64,
    #[serde(default)]
    uploadedfiles: i64,
    #[serde(default)]
    totalfilesize: i64,
    #[serde(default)]
    creationdate: i64,
    #[serde(default)]
    lastupload: i64,
    #[serde(default)]
    apikey: String,
}

/// A file request as exposed to the interface. The public upload key is
/// converted into a ready-to-share URL and never returned as a separate field.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRequest {
    pub id: String,
    pub name: String,
    pub notes: String,
    pub expiry: i64,
    pub max_files: i64,
    pub max_size: i64,
    pub uploaded_files: i64,
    pub total_file_size: i64,
    pub creation_date: i64,
    pub last_upload: i64,
    pub public_url: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRequestDraft {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub notes: String,
    pub expiry: i64,
    pub max_files: i64,
    pub max_size: i64,
}

impl ApiFileRequest {
    fn into_public(self, server: &Url) -> FileRequest {
        let public_url = build_public_url(server, &self.id, &self.apikey);
        FileRequest {
            id: self.id,
            name: self.name,
            notes: self.notes,
            expiry: self.expiry,
            max_files: self.maxfiles,
            max_size: self.maxsize,
            uploaded_files: self.uploadedfiles,
            total_file_size: self.totalfilesize,
            creation_date: self.creationdate,
            last_upload: self.lastupload,
            public_url,
        }
    }
}

fn build_public_url(server: &Url, id: &str, key: &str) -> Option<String> {
    if id.trim().is_empty() || key.trim().is_empty() {
        return None;
    }
    let mut url = server.join("publicUpload").ok()?;
    url.query_pairs_mut()
        .append_pair("id", id)
        .append_pair("key", key);
    Some(url.to_string())
}

fn validate_text(value: &str, max: usize) -> Result<(), CommandError> {
    if value.chars().count() > max {
        return Err(CommandError::new("unsupported"));
    }
    Ok(())
}

fn validate_draft(draft: &FileRequestDraft) -> Result<(), CommandError> {
    if let Some(id) = &draft.id {
        if id.len() > 200 {
            return Err(CommandError::new("unsupported"));
        }
    }
    validate_text(&draft.name, MAX_NAME)?;
    validate_text(&draft.notes, MAX_NOTES)?;
    if draft.expiry < 0
        || !(0..=MAX_LIMIT).contains(&draft.max_files)
        || !(0..=MAX_LIMIT).contains(&draft.max_size)
    {
        return Err(CommandError::new("unsupported"));
    }
    Ok(())
}

/// Gokapi decodes names and notes marked with the `base64:` prefix, which
/// keeps non-ASCII text inside HTTP headers.
fn header_text(value: &str) -> String {
    if value.is_ascii() {
        value.to_string()
    } else {
        format!("base64:{}", BASE64.encode(value))
    }
}

fn parse_list(body: &str, server: &Url) -> Result<Vec<FileRequest>, CommandError> {
    let parsed: Option<Vec<ApiFileRequest>> = serde_json::from_str(body)?;
    let mut requests: Vec<FileRequest> = parsed
        .unwrap_or_default()
        .into_iter()
        .filter(|request| !request.id.trim().is_empty())
        .map(|request| request.into_public(server))
        .collect();
    requests.sort_by(|left, right| {
        right
            .creation_date
            .cmp(&left.creation_date)
            .then_with(|| right.id.cmp(&left.id))
    });
    Ok(requests)
}

pub async fn list(server: &Url, key: &str) -> Result<Vec<FileRequest>, CommandError> {
    let endpoint = server
        .join("api/uploadrequest/list")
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
    parse_list(&body, server)
}

pub async fn save(
    server: &Url,
    key: &str,
    draft: FileRequestDraft,
) -> Result<FileRequest, CommandError> {
    validate_draft(&draft)?;
    let endpoint = server
        .join("api/uploadrequest/save")
        .map_err(|_| CommandError::new("invalid_url"))?;
    let mut request = client(Duration::from_secs(30))?
        .post(endpoint)
        .header("apikey", key)
        .header("name", header_text(&draft.name))
        .header("notes", header_text(&draft.notes))
        .header("expiry", draft.expiry.to_string())
        .header("maxfiles", draft.max_files.to_string())
        .header("maxsize", draft.max_size.to_string());
    if let Some(id) = draft.id.as_deref().filter(|id| !id.trim().is_empty()) {
        request = request.header("id", id);
    }
    let response = request.send().await.map_err(map_reqwest)?;
    let status = response.status();
    let body = response.text().await.map_err(map_reqwest)?;
    if !status.is_success() {
        return Err(map_status(status, &body));
    }
    let parsed: ApiFileRequest = serde_json::from_str(&body)?;
    if parsed.id.trim().is_empty() {
        return Err(CommandError::new("invalid_response"));
    }
    Ok(parsed.into_public(server))
}

pub async fn delete(server: &Url, key: &str, id: &str) -> Result<(), CommandError> {
    if id.trim().is_empty() || id.len() > 200 {
        return Err(CommandError::new("unsupported"));
    }
    let endpoint = server
        .join("api/uploadrequest/delete")
        .map_err(|_| CommandError::new("invalid_url"))?;
    let response = client(Duration::from_secs(30))?
        .delete(endpoint)
        .header("apikey", key)
        .header("id", id)
        .send()
        .await
        .map_err(map_reqwest)?;
    let status = response.status();
    let body = response.text().await.map_err(map_reqwest)?;
    if !status.is_success() {
        return Err(map_status(status, &body));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> Url {
        Url::parse("https://files.example.com/base/").unwrap()
    }

    #[test]
    fn parses_requests_and_converts_the_upload_key_into_a_public_url() {
        let body = r#"[{
            "id":"abc123",
            "userid":2,
            "maxfiles":20,
            "maxsize":512,
            "expiry":1800000000,
            "creationdate":1790000000,
            "lastupload":1795000000,
            "name":"Team documents",
            "notes":"Please upload the final revision",
            "apikey":"guest-secret",
            "uploadedfiles":3,
            "totalfilesize":5242880
        }]"#;
        let requests = parse_list(body, &server()).unwrap();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request.id, "abc123");
        assert_eq!(request.name, "Team documents");
        assert_eq!(request.notes, "Please upload the final revision");
        assert_eq!(request.max_files, 20);
        assert_eq!(request.max_size, 512);
        assert_eq!(request.uploaded_files, 3);
        assert_eq!(request.total_file_size, 5_242_880);
        assert_eq!(request.last_upload, 1_795_000_000);
        assert_eq!(
            request.public_url.as_deref(),
            Some("https://files.example.com/base/publicUpload?id=abc123&key=guest-secret")
        );
        let json = serde_json::to_value(request).unwrap();
        assert!(json.get("apikey").is_none());
        assert!(json.get("publicUrl").is_some());
        assert!(json["publicUrl"]
            .as_str()
            .unwrap()
            .ends_with("key=guest-secret"));
    }

    #[test]
    fn omits_the_public_url_when_the_server_redacts_the_key() {
        let body = r#"[{"id":"abc123","name":"No link","apikey":""}]"#;
        let requests = parse_list(body, &server()).unwrap();
        assert_eq!(requests[0].public_url, None);
    }

    #[test]
    fn accepts_a_null_list_and_drops_entries_without_an_id() {
        assert!(parse_list("null", &server()).unwrap().is_empty());
        let body = r#"[{"id":"","name":"broken"},{"id":"ok","name":"valid"}]"#;
        let requests = parse_list(body, &server()).unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].id, "ok");
    }

    #[test]
    fn sorts_requests_newest_first() {
        let body = r#"[{"id":"old","creationdate":10},{"id":"new","creationdate":20}]"#;
        let requests = parse_list(body, &server()).unwrap();
        assert_eq!(requests[0].id, "new");
        assert_eq!(requests[1].id, "old");
    }

    #[test]
    fn encodes_only_non_ascii_header_values() {
        assert_eq!(header_text("Plain name"), "Plain name");
        assert_eq!(header_text("Città"), "base64:Q2l0dMOg");
        assert_eq!(header_text(""), "");
    }

    #[test]
    fn rejects_invalid_drafts_before_any_request() {
        let valid = FileRequestDraft {
            id: None,
            name: "Name".into(),
            notes: String::new(),
            expiry: 0,
            max_files: 0,
            max_size: 0,
        };
        assert!(validate_draft(&valid).is_ok());
        for draft in [
            FileRequestDraft {
                max_files: -1,
                ..valid.clone()
            },
            FileRequestDraft {
                max_size: MAX_LIMIT + 1,
                ..valid.clone()
            },
            FileRequestDraft {
                expiry: -1,
                ..valid.clone()
            },
            FileRequestDraft {
                name: "x".repeat(MAX_NAME + 1),
                ..valid.clone()
            },
        ] {
            assert_eq!(validate_draft(&draft).unwrap_err().code, "unsupported");
        }
    }
}
