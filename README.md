# Gokapi Desktop

[![CI](https://github.com/blackhornet74/gokapi-desktop/actions/workflows/ci.yml/badge.svg)](https://github.com/blackhornet74/gokapi-desktop/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/blackhornet74/gokapi-desktop)](https://github.com/blackhornet74/gokapi-desktop/releases/latest)
[![License](https://img.shields.io/github/license/blackhornet74/gokapi-desktop)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20macOS-blue)](#install)

A small cross-platform desktop client for [Gokapi](https://github.com/Forceu/Gokapi), the self-hosted file sharing server.

Gokapi Desktop creates expiring download links without opening the web interface: drop files or folders, set expiry and download limits, and copy the link. It runs on Windows, Linux and macOS (Apple Silicon).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/main-dark.png">
  <img src="docs/screenshots/main-light.png" alt="Gokapi Desktop: send, file requests, outbox and sent links">
</picture>

## Features

- Upload multiple files and whole folders (folders are zipped locally before uploading)
- When selecting several files, choose a single ZIP archive (with an editable name) or separate shares
- Paste an image or text from the clipboard
- Expiry, download limit and optional password per upload
- Upload queue with progress and cancellation
- Server-synchronized Sent list with download count, last-download time and expiry, with multi-select and bulk delete from the server
- File requests section: list, create, edit and delete public upload requests, then copy or open the upload link
- Native notification when someone uploads a file to a file request
- Download shared files from Sent with a native save dialog, and expand each file request to download received files individually or as a ZIP
- Tray icon, native notifications for uploads, first downloads and file request uploads, optional autostart; clicking a notification brings the window back to the foreground
- English and Italian interface
- Automatic updates signed with a minisign key

## Requirements

- Gokapi **2.2 or newer** with the API enabled
- An API key with **Upload** and **View** permissions (View keeps the Sent list in sync with the server); add **Delete** to remove files, **Download** to download received files from file requests, **Manage file requests** to manage upload requests, and **Manage logs** (Logs) to show last-download times and receive first-download and file request upload notifications. Enable **Save IP** on the Gokapi server to include the client address in download notifications.

End-to-end encrypted uploads (Gokapi encryption level 3) are **not supported** by the API. Use the official [Gokapi CLI](https://github.com/Forceu/Gokapi) for those uploads.

## Install

Download the installer for your platform from [Releases](https://github.com/blackhornet74/gokapi-desktop/releases):

| Platform | Package |
| --- | --- |
| Windows 10/11 x64 | `.exe` (per-user NSIS installer) |
| Windows 10/11 ARM64 | `.exe` (per-user NSIS installer) |
| Linux x64 / ARM64 | `.AppImage` (automatic updates) or `.deb` (manual updates) |
| macOS 12+ Apple Silicon | `.dmg` |

The builds are **not signed** with an OS code-signing certificate:

- **Windows:** SmartScreen may show a warning on first run. Choose “More info” → “Run anyway” only if you downloaded the file from this repository.
- **macOS:** Gatekeeper blocks the first launch. Right-click the app → **Open**, or run `xattr -dr com.apple.quarantine "/Applications/Gokapi Desktop.app"`. Install the app in `~/Applications` or `/Applications` to allow updates.

## Known limitations

- Builds are not code-signed: first launch needs SmartScreen confirmation on Windows and right-click → Open on macOS.
- End-to-end encrypted uploads (Gokapi encryption level 3) are not available through the API; use the Gokapi CLI.
- On Linux, automatic updates work for the AppImage; the `.deb` package is updated manually.
- On Linux without a Secret Service keyring, the app asks before storing the API key in a `0600` file.
- The active connection is stored as one `connection-v2.json` manifest plus a credential record tied to the exact server URL and connection revision. The manifest never contains the key.
- Existing installations are migrated conservatively: the server URL and preferences, including the existing autostart setting, are kept. The API key must be re-entered once because the old format cannot prove which server the global key belonged to. The legacy Sent cache is not shown; the new cache is rebuilt from the server after the first successful sync.
- The Sent list mirrors the server and refreshes at the interval chosen in Settings (default one minute, manual option available); local-only removal is not available because the server is the source of truth.
- Download notifications read Gokapi's log file: the API key needs **Manage logs** and the server must have **Save IP** enabled. Behind a reverse proxy, configure trusted proxies so Gokapi logs the real client address instead of the proxy.
- Changing the server URL requires entering the API key for the new server and clears the local Sent cache; replacing the API key clears the cache as well.
- Plain `http://` server URLs require explicit confirmation because the API key and file contents are not encrypted on the network; HTTPS is recommended.
- Last-download times and file request upload notifications require the **Logs** permission on the API key; without it the app shows the download count only and cannot notify about received files. Server log rotation can also remove older timestamps.
- There is no post-upload editing of expiry, download limits or passwords; the upload queue is not persisted across restarts. File requests can be managed, but their received files are handled through the Sent list and the Gokapi web interface.
- Bulk deletion reports four outcomes per file: deleted, already absent, failed, and not attempted after a connection change.
- There is no telemetry, crash reporting or cloud sync.

## First run

1. Open the app; the setup wizard appears.
2. Enter the server URL (for example `https://files.example.com`) and an API key created in Gokapi under **API**.
3. Optionally verify the connection: the wizard shows the server upload limit.
4. Choose default expiry and download limit (5 days and unlimited by default), language and autostart.

The API key is stored in the operating-system credential store (Windows Credential Manager, macOS Keychain, Secret Service on Linux). If no keyring is available, the app asks before falling back to a file in its per-user configuration directory. On Unix the file is created with `0600`; on Windows it inherits the permissions of the user profile. The fallback contains the key and the connection identity and is not encrypted at rest. The old global credential and legacy history files are left untouched.

If the referenced credential store becomes unavailable, use **Retry** to reopen the saved connection or explicitly enter a new key. A connection file from a newer version is left intact. When Sent cannot sync, the app shows any matching local history and an availability warning. If that history could not be saved, or comes from a build without cache checkpoints, refresh Sent successfully before making server deletions.

## Updates

The app checks for updates at startup, every six hours while it stays open, when the window returns to the foreground after 30 minutes, and on request from Settings. Updates are downloaded from GitHub Releases and the package is verified with the embedded minisign public key; the `latest.json` manifest provides the signature but is not itself signed. The manifest also carries the matching `CHANGELOG.md` section, which the app shows in a **What's new** window after the update restarts. If an update fails, the current version keeps working; reinstall a previous release manually to roll back.

### Signing key rotation

The update signing key is a maintainer secret. If it is rotated:

1. Generate a new key pair with `npm run tauri signer generate -- -w ~/.tauri/gokapi-desktop.key`.
2. Update `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`.
3. Replace the `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` repository secrets.
4. Publish a release signed with the new key. Users on older versions must install that release manually once, because their embedded public key no longer matches.

## Development

Prerequisites: Node.js 22.12+, Rust 1.90+, platform build dependencies for Tauri (WebView2 on Windows, `libwebkit2gtk-4.1-dev` and `libayatana-appindicator3-dev` on Linux, Xcode command line tools on macOS).

```sh
npm install
npm run tauri dev
```

Frontend only:

```sh
npm run dev
npm test
npm run build
```

Rust checks:

```sh
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
```

## Release

Push a tag such as `v0.1.7`. The release workflow builds all targets, signs the update artifacts, creates a **draft** release and uploads `latest.json`. Review the draft and publish it manually.

Required repository secrets:

- `TAURI_SIGNING_PRIVATE_KEY` — contents of the minisign private key
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` — key password

## Data and privacy

Settings and link history are stored as JSON in the app data directory. The API key is kept in the system credential store and never is written to the repository or sent anywhere except the configured Gokapi server. Update checks contact GitHub Releases; no API key, file content or history is sent to GitHub. The app has no telemetry.

## Documentation

- [Architecture and technical decisions](docs/ARCHITECTURE.md)
- [Independent review hand-off and test evidence](docs/TECHNICAL_REVIEW.md)
- [Response to the independent review](REVIEW_RESPONSE.md)
- [Security policy](SECURITY.md)
- [Changelog](CHANGELOG.md)

## License

MIT. See [LICENSE](LICENSE).
