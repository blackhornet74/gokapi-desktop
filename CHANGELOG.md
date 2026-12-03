# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.7] - 2026-12-03

### Added

- A dedicated full-height Sent tab makes the file list easy to browse, while the send dashboard keeps the compact list
- A "What's new" window after an update shows the changelog of the installed version
- The release workflow embeds the matching `CHANGELOG.md` section in the update manifest
- Update checks continue every six hours while the app stays open and repeat when the window returns to the foreground
- A background update check no longer hides an available update when the network fails

## [0.1.6] - 2026-12-02

### Added

- Optional Christmas theme in Settings, with a fir-tree postage stamp and a festive file drop zone

## [0.1.5] - 2026-12-01

### Added

- Download shared files from Sent with a native save dialog, without opening the browser
- Expand each file request with its uploaded files, sizes and dates, with per-file download and a ZIP download for the whole request
- Clicking a native notification brings the main window to the foreground

## [0.1.4] - 2026-11-30

### Added

- Native notification when a file is uploaded to a file request

## [0.1.3] - 2026-11-30

### Added

- File requests section: list, create, edit and delete public upload requests, with copyable and openable upload links

## [0.1.2] - 2026-11-30

### Added

- Appearance selection in Settings: follow the system, or force the light or dark theme
- Paste clipboard text as a `.txt` file
- Native notification on the first download of a shared file, including the client IP when the server logs it

### Changed

- Reviewed the main window for hierarchy, contrast, typography and keyboard accessibility: visible units, stronger control borders, a clickable drop zone, grouped paste actions, focus-managed dialogs, live queue status and actionable empty states

## [0.1.1] - 2026-11-29

### Added

- Sent list synchronized from the Gokapi server, with download count, last-download time and expiry date
- Configurable server refresh interval, including manual-only mode
- Download count and expiry shown immediately after an upload

### Changed

- The server is the source of truth for Sent; local-only history removal was removed
- Multi-selection now supports deleting the selected files from the server
- Changing the server URL requires the new API key and clears the local Sent cache
- Plain HTTP server URLs require explicit confirmation
- The active connection is now a single V2 manifest with a UUID identity; URL and API key are admitted as one immutable snapshot by upload, deletion and sync
- Existing installations are migrated conservatively: preferences and URL are pre-filled, the API key is requested once, and the legacy history is left untouched but no longer displayed

### Fixed

- Empty Gokapi file lists returned as `null` no longer cause an invalid-response error
- Last-download lookup now sends `timestamp` as the HTTP header required by Gokapi
- Files with unlimited time no longer show their upload date as an expiry date
- Delete confirmation now waits for the asynchronous Tauri dialog before deleting
- The main view no longer crashes after bootstrap with a React hooks error
- Server URL and API key are applied atomically; failed persistence restores the previous credential
- Uploads, deletions and sync results from a previous server/key are discarded
- Legacy or mixed-origin Sent entries are no longer selectable or deletable
- Uploads and deletions are bound to the server shown when the action was confirmed
- Concurrent sync results can no longer overwrite newer uploads or deletions
- Bulk deletion now reports deleted, already absent, failed and not-attempted outcomes per file
- Saving a connection applies the new view before changing autostart; an autostart plugin error no longer leaves the old connection displayed
- ZIP creation propagates enumeration errors, rejects non-regular files and supports ZIP64 entries
- Gokapi's structured file-too-large error and redirect responses are reported correctly
- Temporary files use unique names and can only be removed through backend ownership
- Settings are rolled back in memory when the settings file cannot be written

### Security

- Authenticated API requests no longer follow HTTP redirects
- Raw server error bodies and invalid download URLs are no longer exposed through IPC or stderr
- Connection V2 stores the key only in slotted credential records bound to the exact URL and connection identity; the manifest and history never contain it
- Keyring-unavailable fallback no longer requires deleting a keyring entry before writing the consented file
- The unused frontend opener plugin/capability was removed
- Updated Vitest to 5.1.2 and `zip` to 9.9.0 in response to dependency advisories
- Release workflows use pinned action revisions and validate the tag, versions and required assets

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
