# Security policy

## Reporting a vulnerability

Open a private security advisory on GitHub:
<https://github.com/blackhornet74/gokapi-desktop/security/advisories/new>

Do not publish exploit details in a public issue before a fix is available.

## Scope

- The desktop application and its update mechanism
- The release workflow and the signed update manifest

Out of scope: vulnerabilities in Gokapi itself (report them to the Gokapi project) and issues caused by a compromised operating system or credential store.

## Connection and credential integrity

The active connection is described by `connection-v2.json`, which contains the server URL, a UUID connection revision and the credential source/slot, but never the API key. The key is stored in a slotted keyring entry or, only after explicit consent, a `0600` fallback file; each record also stores the exact server URL and connection revision. Commands admit one immutable connection snapshot and reject an operation whose expected revision no longer matches.

Legacy `settings.json`, `history.json`, the global keyring entry and the old fallback file are not used as the active V2 connection. They remain on disk during migration and are not deleted automatically.

## Update integrity

Releases are signed with a minisign key. The private key is stored only in the repository's encrypted secrets and never committed. The application refuses updates whose signature does not match the embedded public key.
