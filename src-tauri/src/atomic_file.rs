use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub struct PreparedFile {
    destination: PathBuf,
    temporary: PathBuf,
    renamed: bool,
}

impl PreparedFile {
    pub fn json<T: serde::Serialize>(destination: &Path, value: &T) -> io::Result<Self> {
        let bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
        let (prepared, mut file) = Self::open(destination)?;
        let written = file.write_all(&bytes).and_then(|()| file.sync_all());
        drop(file);
        written?;
        Ok(prepared)
    }

    fn open(destination: &Path) -> io::Result<(Self, File)> {
        fs::create_dir_all(parent(destination))?;
        let temporary = destination.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&temporary)?;
        Ok((
            Self {
                destination: destination.to_path_buf(),
                temporary,
                renamed: false,
            },
            file,
        ))
    }

    pub fn replace(mut self) -> io::Result<()> {
        // rename replaces an existing file on the same volume, including Windows.
        fs::rename(&self.temporary, &self.destination)?;
        self.renamed = true;
        sync_parent(&self.destination)
    }
}

impl Drop for PreparedFile {
    fn drop(&mut self) {
        if !self.renamed {
            let _ = fs::remove_file(&self.temporary);
        }
    }
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

pub fn sync_parent(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(parent(path))?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn temporary_file_is_private_before_the_first_write() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let (temporary, file) = PreparedFile::open(&dir.join("state.json")).unwrap();
        let metadata = file.metadata().unwrap();
        assert_eq!(metadata.len(), 0);
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        drop(file);
        drop(temporary);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn replaces_existing_file_and_discards_an_uncommitted_candidate() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let path = dir.join("state.json");
        PreparedFile::json(&path, &"first")
            .unwrap()
            .replace()
            .unwrap();
        {
            let candidate = PreparedFile::json(&path, &"second").unwrap();
            assert!(candidate.temporary.is_file());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    fs::metadata(&candidate.temporary)
                        .unwrap()
                        .permissions()
                        .mode()
                        & 0o777,
                    0o600
                );
            }
            assert_eq!(fs::read_to_string(&path).unwrap(), "\"first\"");
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        PreparedFile::json(&path, &"second")
            .unwrap()
            .replace()
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "\"second\"");
        fs::remove_dir_all(dir).unwrap();
    }
}
