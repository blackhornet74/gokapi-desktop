# Architecture and technical decisions

Status: review hand-off for the unreleased changes after `v0.1.0`.
Last updated: 2026-11-28.

The independent reviewer's findings and the point-by-point response are in
[`REVIEW_RESPONSE.md`](../REVIEW_RESPONSE.md). This document describes the
current implementation after the review corrections.

This document describes the current implementation. It is intentionally limited
to facts that can be verified in the repository; it does not propose a redesign.

## 1. Scope

Gokapi Desktop is a cross-platform client for a self-hosted
[Gokapi](https://github.com/Forceu/Gokapi) server. It uploads files, creates
expiring download links, keeps the Sent list aligned with the server, and
deletes files from the server.

The application does not embed a Gokapi server. It uses the public Gokapi HTTP
API over the network and stores only local settings, a local history cache and
the API key.

## 2. System context

```text
┌──────────────────────────────┐        HTTPS/HTTP        ┌────────────────────┐
│ Gokapi Desktop               │  ──────────────────────► │ Gokapi server      │
│                              │                          │                    │
│ React renderer               │                          │ /api/info/config   │
│   ↕ Tauri IPC                │                          │ /api/files/add     │
│ Rust core                    │                          │ /api/files/list    │
│   ├─ HTTP client             │                          │ /api/files/delete  │
│   ├─ local JSON state        │                          │ /api/logs/get      │
│   ├─ OS credential store     │                          └────────────────────┘
│   └─ ZIP / OS integrations   │
└──────────────────────────────┘
```

The renderer never performs HTTP requests to Gokapi. All network access is in
the Rust process; the renderer only calls Tauri commands. This is reflected in
the CSP in `src-tauri/tauri.conf.json`, which allows IPC connections but no
remote HTTP origins.

## 3. Components

### Frontend (`src/`)

| Path | Responsibility |
| --- | --- |
| `App.tsx` | Application state, bootstrap, upload queue, sync loop, settings, update flow, dialogs |
| `api.ts` | Tauri command adapter; browser mocks used by `npm run dev` and tests |
| `types.ts` | Shared frontend types, mirrored by Rust serialization names |
| `components/` | Drop zone, upload queue, history list, settings, archive dialog, update banner, wizard |
| `i18n.ts` | English and Italian dictionaries and interpolation |
| `expiry.ts` | Expiry classification (`none`, `normal`, `soon`, `expired`) |
| `archive.ts`, `dedupe.ts` | ZIP naming/suggestions and queue path deduplication |
| `styles.css` | Light/dark responsive UI |

The frontend is a single window React application. There is no router and no
separate state library.

### Rust core (`src-tauri/src/`)

| Path | Responsibility |
| --- | --- |
| `lib.rs` | Tauri builder, single-instance plugin, tray, window close-to-tray, command registration |
| `commands.rs` | IPC boundary; validation, upload orchestration, history commands, archive creation |
| `gokapi.rs` | Gokapi API client, upload streaming/progress, list/log parsing, delete |
| `state.rs` | Settings and history persistence; in-memory job cancellation map |
| `credentials.rs` | OS keyring access and explicit fallback file |
| `zip.rs` | Local ZIP creation for folders and multi-file archives |
| `error.rs` | Serializable command error (`code`, optional `detail`) |

### OS integrations

Tauri 2 plugins provide the tray, native dialogs, notifications, autostart,
clipboard access, single-instance behavior and signed updates. Opening the
saved server URL uses the Rust `opener` crate, not a renderer capability.
Capabilities are restricted to the main window in
`src-tauri/capabilities/default.json`.

## 4. Runtime flows

### Startup

1. `bootstrap` returns settings, the local history cache, key presence/source,
   the application version and the current connection generation.
2. The cache is filtered at load: entries without a server identity, entries
   from another server, entries from a previous persisted connection generation,
   or legacy-format entries are discarded. A cache schema migration clears
   pre-identity caches once.
3. If a key and server URL exist, the renderer calls `sync_history`.
4. Sync replaces the local history cache with the server list only while the
   history and connection generations are unchanged. If sync is forbidden, the
   cache remains visible and the UI shows a warning.

### Upload

1. Files/folders are added to an in-memory queue.
2. A folder, or a multi-file archive chosen by the user, is zipped locally in
   the OS temporary directory.
3. `upload_file` reads the server configuration, checks the configured maximum
   file size, and rejects end-to-end encrypted servers.
4. One multipart request is sent to `/api/files/add`, streaming from disk and
   emitting `upload-progress` events.
5. On success the returned file info is added only if the connection generation
   is still the one captured at the start; otherwise the result is marked stale
   and the Sent list is refreshed. The link is copied/notified by the renderer.
6. Temporary archives are deleted after the attempt; temporary clipboard
   images are also marked for cleanup.

### Sent synchronization

`sync_history`:

1. Calls `/api/files/list` with the `apikey` header.
2. Treats a JSON `null` list as an empty list (Gokapi behavior when no files
   are active).
3. Optionally calls `/api/logs/get` with `timestamp: 0` as an HTTP header, not
   a query parameter.
4. Parses download log lines to derive the last download per file.
5. Filters download URLs that are not same-origin with the configured server.
6. Sorts by upload time and replaces the local cache only if no upload,
   deletion, newer sync or connection change occurred while the request was in
   flight.

The server is the source of truth. Local-only removal was deliberately removed
from the UI because the next sync would restore those entries.

### Delete

`delete_remote` / `delete_remote_many` verify that the expected server URL
matches the current settings, that the IDs belong to the current history
generation and server, and call `/api/files/delete` with the file ID in the
`id` header. The cache is updated only if the connection generation is still
current. A 404 with Gokapi error code 5 is treated as already deleted.
Destructive actions are confirmed with the asynchronous Tauri dialog
(`await window.confirm(...)`).

### Updates

The updater checks the GitHub Releases endpoint at startup and when requested
from Settings. The update manifest and artifacts are verified with the minisign
public key embedded in `tauri.conf.json`; the manifest supplies the package
signature but is not itself signed. The private key and password exist only as
GitHub Actions secrets and are not in the repository.

## 5. Data and persistence

| Data | Location | Notes |
| --- | --- | --- |
| Settings | app config directory, `settings.json` | Server URL, default expiry/downloads, language, refresh interval, persisted connection generation |
| History cache | app config directory, `history.json` | Last server snapshot; entries carry server URL and connection generation; legacy/other-server/old-generation entries are dropped at startup |
| API key | OS credential store | Windows Credential Manager, macOS Keychain, Secret Service |
| API key fallback | app config directory, `api-key` | Only after explicit consent; `0600` on Unix, inherited app-data permissions on Windows |
| Upload queue | renderer memory | Not persisted across restarts |
| Temporary archives/images | app-specific subdirectory of the OS temporary directory | Created with unique names, owned by the backend registry, removed after upload/cancel or at next startup |

Writes use a temporary file plus rename. The API key is never written to the
frontend after bootstrap and never included in history or settings JSON.

## 6. Security model

- Server URLs are normalized; embedded credentials, query strings and
  fragments are rejected.
- Authenticated API calls do not follow HTTP redirects, so the `apikey` header
  cannot be forwarded to another origin.
- Download URLs returned by the server must have the same origin as the
  configured server.
- The portal command only opens the saved server URL.
- ZIP creation rejects symlinks and non-regular files, and sanitizes archive
  names; duplicate top-level names are rejected.
- Temporary files are tracked by backend ownership; a renderer-supplied
  `temporary` flag cannot delete an arbitrary path.
- The API key is held by the Rust process after setup. The renderer sees it
  only while the user enters/verifies it in the wizard or settings dialog.
- Tauri capabilities are scoped to the main window.
- No telemetry, crash reporting or cloud sync exists.
- Builds are not OS code-signed; update artifacts are minisign-signed.

## 7. Architecture decisions

### ADR-001 — Tauri 2 + React instead of a platform-specific client

**Decision:** use a Tauri 2 Rust core with a React/TypeScript renderer.
**Why:** one codebase for Windows, Linux and macOS; native OS integration;
smaller runtime than an embedded browser framework.
**Consequences:** WebView2/WebKitGTK system dependencies and a split
frontend/Rust error model.

### ADR-002 — the Gokapi server is the source of truth for Sent

**Decision:** replace the local history cache from `/api/files/list`; do not
offer local-only removal.
**Why:** the same API key on multiple computers must show the same uploads.
**Consequences:** sync needs the `View` permission; without it the cache is a
fallback and the UI warns. Delete must be a server action. Every cache entry
carries the server URL and the connection generation; results from an older
server or key are discarded.

### ADR-003 — API key in the OS credential store

**Decision:** store the key with the `keyring` crate; offer a file fallback only
after explicit user consent.
**Why:** avoid keeping a reusable secret in plain application state or logs.
**Consequences:** Linux without a Secret Service needs the fallback; the
fallback file is protected by OS permissions, not encrypted at rest. The
credential is still global rather than profile-scoped, but URL and key are
activated by one `save_connection` transaction: the URL is validated before
the key is written, the previous key is restored if settings persistence fails,
and any key or URL change increments a persisted connection generation and
clears the Sent cache.

### ADR-004 — derive last-download time from server logs

**Decision:** use `/api/logs/get` to derive the latest download timestamp;
treat it as optional.
**Why:** the files API exposes `DownloadCount` but not the last-download time.
**Consequences:** requires the `Logs` permission; missing/rotated logs mean the
timestamp is unavailable while the count remains correct.

### ADR-005 — archive folders and multi-file selections locally

**Decision:** create ZIPs on the client and upload the archive as one file.
**Why:** the Gokapi API has no server-side folder/archive endpoint.
**Consequences:** disk/temporary-space use proportional to the selection;
symlinks and duplicate top-level names are rejected; the archive name is
editable.

### ADR-006 — single streaming multipart upload

**Decision:** send one multipart request with a streaming body and progress
events.
**Why:** simple interoperability with Gokapi 2.2+ and cancelable transfers.
**Consequences:** no chunked/resumable upload; the server's chunk size is read
but not used; very large uploads are limited by the server maximum and the
30-minute request timeout.

### ADR-007 — signed updates, unsigned OS binaries

**Decision:** publish signed Tauri updater artifacts but do not buy OS
code-signing certificates.
**Why:** update integrity without a recurring certificate cost.
**Consequences:** SmartScreen/Gatekeeper warnings on first install; users must
verify the download source.

### ADR-008 — no telemetry or cloud dependency

**Decision:** keep all state local except Gokapi API calls.
**Why:** the application manages private file-sharing links and API keys.
**Consequences:** no remote diagnostics; support relies on user-provided error
codes and local logs.

## 8. Constraints

- Gokapi 2.2 or newer, API enabled.
- Rust 1.90 or newer (the declared and actually required minimum for the
  resolved Tauri toolchain).
- API key needs `Upload` and `View`; `Delete` for deletion and `Logs` for
  last-download times.
- End-to-end encrypted uploads (Gokapi encryption level 3) are not supported
  by the REST API used here.
- Windows 10/11, Linux x64/ARM64, macOS 12+ Apple Silicon are the release
  targets; builds are unsigned by the OS vendor.
- No automated integration environment with a live Gokapi server is included.
- The current version fields (`package.json`, `Cargo.toml`, `tauri.conf.json`)
  are still `0.1.0`; the changes after tag `v0.1.0` are unreleased.

## 9. Known limitations and incomplete work

These are current limitations, not commitments to a roadmap.

1. **End-to-end encrypted uploads** are not available through the API; the app
   returns `e2e_required` when the server reports E2E enabled.
2. **No post-upload editing** of expiry, download limit, password or filename.
3. **No file-request, hotlink or multi-user administration UI.**
4. **No chunked/resumable uploads.** The request is a single multipart stream.
5. **Queue is in-memory only.** Closing the app loses queued/failed items.
6. **Last-download is best effort.** It depends on `Logs` permission and
   retained server logs; otherwise the UI displays `—`.
7. **Sync needs `View`.** Without it, only the local cache is shown and the app
   displays a warning; local-only cleanup actions were intentionally removed.
8. **No OS code signing.** Windows SmartScreen and macOS Gatekeeper warn on
   first launch; Linux `.deb` updates are manual.
9. **The API key is global, not per-server profile.** URL and key are activated
   together and the cache is generation-scoped, but a multi-profile credential
   archive is not implemented.
10. **No automated UI/E2E tests.** Unit tests cover pure frontend helpers and
    Rust parsing/archive logic; the delete-confirm and live sync flows were
    smoke-tested manually. An App mount test covers bootstrap and wizard
    transitions.
11. **No release has been published for the unreleased fixes.** `v0.1.0` is
    the latest published tag; the current branch is ahead of it.

## 10. References

- Functional and review hand-off: [`docs/TECHNICAL_REVIEW.md`](TECHNICAL_REVIEW.md)
- User-facing usage and install: [`README.md`](../README.md)
- Security policy: [`SECURITY.md`](../SECURITY.md)
