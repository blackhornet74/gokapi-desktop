# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Sent list synchronized from the Gokapi server, with download count, last-download time and expiry date
- Configurable server refresh interval, including manual-only mode
- Download count and expiry shown immediately after an upload

### Changed

- The server is the source of truth for Sent; local-only history removal was removed
- Multi-selection now supports deleting the selected files from the server

### Fixed

- Empty Gokapi file lists returned as `null` no longer cause an invalid-response error
- Last-download lookup now sends `timestamp` as the HTTP header required by Gokapi
- Files with unlimited time no longer show their upload date as an expiry date
- Delete confirmation now waits for the asynchronous Tauri dialog before deleting

## [0.1.0] - 2026-11-26

### Added

- Cross-platform Tauri + React application replacing the Windows-only PowerShell widget
- Wizard for server URL and API key with connection verification
- Uploads of files and folders, clipboard images, expiry, download limits and passwords
- When several files are selected, choose between one ZIP archive (with an editable name) or separate shares
- Upload queue with progress and cancellation
- Local history with copy, remove and delete-from-server actions
- Tray icon, notifications and optional autostart
- English and Italian interface
- Signed automatic updates from GitHub Releases
