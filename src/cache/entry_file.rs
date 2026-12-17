//! One cache file, read or published in a single blocking job.
use std::path::{Path, PathBuf};

use async_fs_io::FsError;

/// The largest cache file read back.
const MAX_ENTRY_BYTES: usize = 1 << 32;

/// A cache file read whole, or published whole by a rename onto its path.
///
/// Each operation is one job on the blocking pool: a lookup is the read
/// itself, and a publication writes a unique temporary sibling and renames
/// it into place in the same job, so a partial file is never visible.
#[derive(Debug, Clone)]
pub(crate) struct EntryFile {
    path: PathBuf,
}

impl EntryFile {
    /// The cache file at `path`.
    pub(crate) fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
        }
    }

    /// The file's bytes, or `None` when it does not exist.
    pub(crate) async fn read(&self) -> Result<Option<Vec<u8>>, FsError> {
        let path = self.path.clone();
        async_fs_io::with_blocking_fs(move |fs| match fs.read_bounded(&path, MAX_ENTRY_BYTES) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == Some(std::io::ErrorKind::NotFound) => Ok(None),
            Err(error) => Err(error),
        })
        .await
    }

    /// Write `bytes` under a unique temporary name and rename it onto the
    /// path; the temporary file is removed when either step fails.
    pub(crate) async fn publish(&self, bytes: Vec<u8>) -> Result<(), FsError> {
        let path = self.path.clone();
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(format!(".{}.partial", uuid::Uuid::new_v4()));
        let partial = path.with_file_name(name);
        async_fs_io::with_blocking_fs(move |fs| {
            let published = fs
                .write_bytes(&partial, &bytes)
                .and_then(|()| fs.rename(&partial, &path));
            if let Err(error) = published {
                return match fs.remove_file(&partial) {
                    Err(cleanup) if cleanup.kind() != Some(std::io::ErrorKind::NotFound) => {
                        Err(FsError::Cleanup {
                            primary: Box::new(error),
                            cleanup: Box::new(cleanup),
                        })
                    }
                    _ => Err(error),
                };
            }
            Ok(())
        })
        .await
    }
}
