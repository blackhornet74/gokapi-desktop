use std::fs;
use std::path::PathBuf;

use keyring::Entry;

use crate::state::AppState;

pub const SERVICE: &str = "io.github.blackhornet74.gokapi-desktop";
const ACCOUNT: &str = "api-key";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    Keyring,
    File,
}

impl KeySource {
    pub fn as_str(self) -> &'static str {
        match self {
            KeySource::Keyring => "keyring",
            KeySource::File => "file",
        }
    }
}

fn file_path(state: &AppState) -> PathBuf {
    state.data_dir.join("api-key")
}

fn keyring_entry() -> Result<Entry, String> {
    Entry::new(SERVICE, ACCOUNT).map_err(|error| error.to_string())
}

pub fn load_keyring() -> Option<String> {
    let entry = keyring_entry().ok()?;
    match entry.get_password() {
        Ok(key) if !key.trim().is_empty() => Some(key),
        _ => None,
    }
}

pub fn load_file(state: &AppState) -> Option<String> {
    fs::read_to_string(file_path(state))
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub fn status(state: &AppState) -> (bool, Option<KeySource>) {
    if load_keyring().is_some() {
        return (true, Some(KeySource::Keyring));
    }
    if load_file(state).is_some() {
        return (true, Some(KeySource::File));
    }
    (false, None)
}

pub fn load(state: &AppState) -> Option<String> {
    load_keyring().or_else(|| load_file(state))
}

pub fn save_keyring(key: &str) -> Result<(), String> {
    keyring_entry()?
        .set_password(key)
        .map_err(|error| error.to_string())
}

pub fn delete_keyring() -> Result<(), String> {
    let entry = keyring_entry()?;
    match entry.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

pub fn save_file(state: &AppState, key: &str) -> std::io::Result<()> {
    let path = file_path(state);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(key.as_bytes())?;
        file.sync_all()?;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    {
        fs::write(&temporary, key)?;
    }
    if let Err(error) = fs::rename(&temporary, &path) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

pub fn delete_file(state: &AppState) -> std::io::Result<()> {
    match fs::remove_file(file_path(state)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_the_fallback_key_atomically() {
        let directory =
            std::env::temp_dir().join(format!("gokapi-credentials-test-{}", uuid::Uuid::new_v4()));
        let state = AppState::new(directory.clone());
        fs::write(file_path(&state), b"old-key").unwrap();

        save_file(&state, "new-key").unwrap();
        assert_eq!(fs::read_to_string(file_path(&state)).unwrap(), "new-key");
        assert!(!file_path(&state).with_extension("tmp").exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(file_path(&state))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        delete_file(&state).unwrap();
        assert!(!file_path(&state).exists());
        let _ = fs::remove_dir_all(directory);
    }
}
