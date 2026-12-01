# Independent technical review hand-off

Status: ready for independent review. No new features or refactoring were
introduced in this documentation change.

The reviewer's findings and the point-by-point response are in
[`REVIEW_RESPONSE.md`](../REVIEW_RESPONSE.md). This file records the state that
was handed to the reviewer; the response records the subsequent corrections.

Date: 2026-11-28.

## 1. What to review

- Correctness of the server-synchronized Sent list, including download count,
  last-download time and expiry.
- Correctness of destructive actions, especially the asynchronous confirmation
  dialog on Tauri 2.
- Security of API-key storage, URL handling, uploads, archives and updates.
- Robustness of the Gokapi API integration against partial/empty/malformed
  responses.
- Reliability of local state and cache updates.
- Accuracy of the documentation and completeness of the test story.

Out of scope for this review: feature requests, version bump, release
publication, social announcements and refactoring.

## 2. Repository snapshot

| Item | Value |
| --- | --- |
| Repository | `https://github.com/blackhornet74/gokapi-desktop` |
| Branch | `main` |
| Functional baseline before this documentation commit | `aba18fd` (`fix(ui): wait for the async confirm dialog before deleting`) |
| Latest published tag | `v0.1.0` |
| Commits after `v0.1.0` at hand-off | 9 before the documentation commit |
| Working tree before documentation changes | clean |
| Remote push of this review package | intentionally not performed |
| Version fields | `0.1.0` in `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json` |

The commit hash of the review package is communicated in the hand-off message.
It is a local commit on `main`; it has not been pushed or released.

The functional baseline contains the following unreleased changes after
`v0.1.0`:

- Sent list synchronized from `/api/files/list` with download count, expiry and
  optional last-download time.
- Configurable server refresh interval.
- Handling of a `null` file list.
- Correct `timestamp` header for `/api/logs/get`.
- Correct handling of Gokapi's `UnlimitedTime` flag.
- Awaiting the asynchronous Tauri confirmation dialog before deleting.

## 3. Functional requirements

The review should check these requirements against the current code and UI.

| ID | Requirement | Main implementation |
| --- | --- | --- |
| FR-01 | First-run setup asks for server URL and API key, optionally verifies the connection and stores the key securely | `Wizard.tsx`, `verify_server`, `save_connection` |
| FR-02 | Settings allow server URL, default expiry, default download limit, language, refresh interval and autostart | `SettingsDialog.tsx`, `save_connection` |
| FR-03 | Upload one or more files; upload folders as local ZIP archives; paste a clipboard image | `App.tsx`, `commands.rs`, `zip.rs` |
| FR-04 | For several files, choose one named ZIP or separate shares | `ArchiveDialog.tsx`, `prepare_archive`, `zip.rs` |
| FR-05 | Set expiry days (`0` = unlimited), download limit (`0` = unlimited) and optional password | `UploadOptions`, `upload_path` |
| FR-06 | Show upload progress, allow cancellation, copy generated links and notify on completion | `UploadQueue.tsx`, `upload-progress`, `cancel_upload` |
| FR-07 | Keep Sent aligned with the server, manually or at the configured interval | `sync_history`, `refreshHistory` |
| FR-08 | Show download count, last-download time (best effort) and expiry per Sent item | `HistoryList.tsx`, `gokapi.rs` |
| FR-09 | Delete one or several files from the server after explicit confirmation | `delete_remote`, `delete_remote_many`, `App.tsx` |
| FR-10 | Offer signed automatic updates and keep the app usable if an update fails | updater plugin, `UpdateBanner.tsx` |
| FR-11 | English/Italian UI, tray icon, close-to-tray, optional hidden autostart | `i18n.ts`, `lib.rs`, autostart plugin |
| FR-12 | Do not send telemetry or store the API key in settings/history | `state.rs`, `credentials.rs`, `SECURITY.md` |

## 4. Non-functional requirements

- **Security:** key stored in OS credential store; explicit fallback consent;
  URL validation; same-origin download links; symlink rejection in archives;
  signed updates; no telemetry.
- **Privacy:** server URL, settings and history remain local; only Gokapi API
  requests leave the machine.
- **Compatibility:** Gokapi 2.2+; Windows 10/11 x64/ARM64, Linux x64/ARM64,
  macOS 12+ Apple Silicon.
- **Resilience:** local history is a cache/fallback when sync permission is
  missing; missing logs do not block the list; update failure keeps the current
  version usable.
- **Maintainability:** strict TypeScript, Rust formatting/clippy checks, unit
  tests for parsing and archive helpers, CI on every push/PR.

## 5. Architecture

See [`docs/ARCHITECTURE.md`](ARCHITECTURE.md) for the component map, data flows,
persistence, security model and ADR-style decisions.

In short:

```text
React renderer → Tauri IPC → Rust commands → Gokapi HTTP API
                         ├─ connection-v2.json + slotted credential record
                         ├─ history-v2.json
                         ├─ OS credential store
                         ├─ local ZIP creation
                         └─ tray / notifications / updater
```

All Gokapi HTTP traffic is in Rust. The renderer receives no API key from
`bootstrap`; it only handles the key while the user types or verifies it.

## 6. Dependencies and toolchain

### Runtime

- Gokapi server 2.2 or newer, API enabled.
- Tauri 2 runtime (WebView2 on Windows, WebKitGTK on Linux, WebKit on macOS).

### Frontend (manifest ranges; exact versions in `package-lock.json`)

- React 19 / React DOM 19
- Tauri API and plugins 2.x: autostart, clipboard-manager, dialog,
  notification, process, updater
- TypeScript 5.8, Vite 6, Vitest 5, happy-dom (dev/build/test)

Verified resolved versions at hand-off include React 19.3.1, Vite 6.4.6,
Vitest 5.1.2, TypeScript 5.8.3, Tauri CLI 2.12.6.

### Rust (manifest ranges; exact versions in `src-tauri/Cargo.lock`)

- `tauri` 2 with `tray-icon`
- `tauri-plugin-*` 2 for single-instance, updater, process, notification,
  autostart, dialog and clipboard
- `reqwest` 0.12 with rustls, multipart, JSON and streaming
- `tokio` 1, `tokio-util` 0.7, `futures-util` 0.3
- `serde`/`serde_json`, `chrono`, `url`, `uuid`
- `keyring` 3 with Apple, Windows and Secret Service backends
- `zip` 9.9.0, `arboard` 3, `image` 0.25
- Minimum Rust version declared: 1.90; local verification used Rust 1.100.0.

### Development prerequisites

- Node.js 22.12+ (CI uses Node 22; local verification used Node 26.13.1)
- Rust stable and Cargo
- Tauri platform dependencies:
  - Windows: WebView2 and the Visual Studio build tools
  - Linux: `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`,
    `librsvg2-dev`, `patchelf`, `libssl-dev`
  - macOS: Xcode command line tools

## 7. Installation, build and test

### Install dependencies

```sh
npm ci
```

### Run the desktop app in development

```sh
npm run tauri dev
```

### Frontend only

```sh
npm run dev
npm test
npm run build
```

The browser-only mode uses the mocks in `src/api.ts`; it does not contact a
real Gokapi server.

### Rust checks

```sh
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
```

### Build installers

```sh
npx tauri build
```

Release builds require `TAURI_SIGNING_PRIVATE_KEY` and
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; they are repository secrets and must not
be added to the working tree. The release workflow builds Windows x64/ARM64,
Linux x64/ARM64 and macOS Apple Silicon packages, creates a draft release and
uploads `latest.json`.

### Manual smoke-test scenarios

Automated tests do not require a live server. The following scenarios require a
test Gokapi instance and an API key with `Upload`, `View`, `Delete` and
(preferably) `Logs`:

1. First-run wizard with valid and invalid URL/key; verify connection.
2. Upload a file with expiry and download limit; copy the link; download it.
3. Upload a folder; confirm the ZIP contents and cleanup.
4. Paste an image from the clipboard; confirm upload and temporary cleanup.
5. Sync from a second computer with the same key; compare Sent lists.
6. Verify download count and last-download time before/after a download.
7. Verify `0` days displays “No expiry” even though Gokapi stores an
   `ExpireAt` value.
8. Delete one file and a multi-selection; cancel the dialog and confirm it
   leaves the file untouched; then confirm deletion.
9. Change the refresh interval, restart the app and verify persistence.
10. Verify that an empty API-key field keeps the existing key and that an empty
    server URL is rejected; there is no user-facing reset action.

## 8. Test evidence from this preparation

Environment: Windows, Node 26.13.1, npm 12.2.3, Rust 1.100.0, Cargo 1.100.0,
Tauri CLI 2.12.6.

| Check | Result |
| --- | --- |
| `npm test` | 8 test files, 25 tests passed (bootstrap/wizard, stale sync/delete, bulk summary, autostart failure) |
| `npm run build` | TypeScript check and Vite production build passed |
| `npm audit --omit=dev` | 0 production vulnerabilities reported |
| `npm audit` (full) | 0 vulnerabilities reported after the Vitest 5 update |
| `cargo fmt -- --check` | passed |
| `cargo test` | 29 tests passed on Windows (30 on Linux with the Unix symlink test) |
| `cargo clippy --all-targets -- -D warnings` | passed |
| CI run `46182406121` for `aba18fd` | frontend and rust jobs successful |
| `cargo audit` | 0 vulnerabilities; 6 maintenance/unsoundness warnings remain (RV-25) |

The live-server smoke tests from development (sync, log timestamp, unlimited
expiry and delete confirmation) are not encoded as automated integration tests;
they require credentials that are intentionally not in the repository.

## 9. Secrets and sensitive-data audit

Heuristic scans were run over tracked files and the reachable Git history.

Checked patterns included:

- private-key blocks (`BEGIN ... PRIVATE KEY`)
- AWS access-key IDs
- GitHub tokens and fine-grained PATs
- Slack, Google, npm, OpenAI/Stripe-style tokens
- connection strings with embedded credentials
- JWT-like strings
- generic `password`/`secret`/`api_key`/`token` assignments with literal values
- tracked `.env`, `.pem`, `.key`, `.p12`, `.pfx`, keystore and SSH key names

Result: **no high-confidence secret pattern and no secret-bearing filename was
found in the working tree or in the reachable history.**

Additional observations:

- `src-tauri/tauri.conf.json` contains the minisign **public** key. This is
  intentionally public; the private key/password are GitHub Actions secrets.
- Workflows reference `TAURI_SIGNING_PRIVATE_KEY`,
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` and `GITHUB_TOKEN` by name only.
- README screenshots use demo data (`files.example.com`, mock filenames); the
  wizard screenshot has an empty API-key field.
- `.gitignore` covers build output and logs but does not explicitly ignore
  `.env*`, `*.pem`, `*.key` or signing artifacts. Nothing of that kind is
  currently tracked; adding ignore rules is a recommended hardening follow-up,
  not part of this documentation commit.
- The scan is heuristic, not a guarantee. An independent reviewer may run
  `gitleaks`/`trufflehog` or an equivalent tool as a second opinion.

## 10. Known errors, limitations and test gaps

No automated test currently fails.

Known product limitations and incomplete areas:

- End-to-end encrypted uploads are rejected (`e2e_required`).
- No post-upload editing, hotlinks or administration UI. File requests can be
  listed, created, edited, deleted and shared; their received files are not
  browsed or downloaded from the request view.
- No chunked/resumable uploads; one streaming multipart request is used.
- The upload queue is not persisted across restarts.
- Last-download time and file request upload notifications depend on `Logs`
  permission and retained server logs.
- Downloads from the file request view require the `Download` permission on
  the API key; Sent links open the public Gokapi download page instead.
- Sync requires `View`; without it the local cache remains with a warning.
- `remove_history` and `save_settings`/`save_api_key` commands were removed from
  the IPC surface; connection changes now use `save_connection`.
- Uploads cap the local history at 100 entries, but a server sync replaces it
  with the full server list; the 100-entry cap is not a global invariant.
- Builds are not OS code-signed; Linux `.deb` updates are manual.
- The V2 connection is single-profile: the active key is bound to one URL and
  UUID revision, but there is no profile manager for switching between saved
  accounts.
- Migration deliberately hides the legacy local history until the confirmed
  connection performs a successful sync or new upload; remote files are never
  deleted.
- `cargo audit` reports 6 maintenance/unsoundness warnings (chrono,
  proc-macro-error, zbus_names, zvariant, zvariant_derive and glib), with no
  fixed upgrade for most of them. No RustSec vulnerability was reported after
  the `zip` 9.9.0 upgrade.
- Current fixes are unreleased and the version fields remain `0.1.0`.

Test gaps:

- No automated test against a live or containerized Gokapi server.
- Network failure, timeout and malformed-body paths remain partly covered by
  code review and error mapping rather than a simulated transport.
- Native keyring behavior is not exercised in CI; file fallback and an
  in-memory unavailable-keyring store are covered by Rust tests.
- RustSec maintenance/unsoundness warnings remain for transitive Linux/GTK and
  chrono dependencies; see the known limitations above.

## 11. Reviewer checklist

- [ ] Confirm no secret or private key is present in tracked files or history.
- [ ] Review API-key lifecycle (wizard/settings → keyring/fallback → commands).
- [ ] Review URL normalization and same-origin checks for SSRF/open-redirect
      style issues.
- [ ] Review upload size, timeout, cancellation and temporary-file cleanup.
- [ ] Review ZIP path handling, symlink rejection and duplicate-name handling.
- [ ] Review sync/cache consistency, permission failures and deletion races.
- [ ] Review the asynchronous `window.confirm` usage and all destructive paths.
- [ ] Review updater endpoint/key handling and release workflow trust boundary.
- [ ] Review error mapping and whether server error details can leak secrets.
- [ ] Review the known limitations and decide which are release blockers.
- [ ] Confirm the documentation matches the code at the review commit.

## 12. Hand-off state

- Review package: local commit on `main`, not pushed.
- No tag, release, installer publication or social announcement was made.
- The installed local test build is a development artifact, not a published
  release.
- The reviewer should report findings against the review commit and may propose
  follow-up changes; this preparation intentionally stops before any fix.
