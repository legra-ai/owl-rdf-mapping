//! One cache file, read or published in a single blocking job.
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};

use async_fs_io::{AsyncFile, FsError, Operation};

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

    /// Where the file is.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Remove the file if it exists.
    pub(crate) async fn remove(&self) -> Result<(), FsError> {
        async_fs_io::remove_if_exists(&self.path).await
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

    /// The section of the file a trailer of `N` bytes locates: `span` maps
    /// the file length and its trailer to the section. The file is opened,
    /// and its trailer and section read, without reading the rest.
    pub(crate) async fn read_tail<const N: usize>(
        &self,
        span: fn(usize, [u8; N]) -> Option<Range<usize>>,
    ) -> Result<Tail, FsError> {
        let Some(file) = AsyncFile::open_if_exists(&self.path).await? else {
            return Ok(Tail::Absent);
        };
        let path = self.path.clone();
        file.with_blocking_io(move |file| {
            let failed = |error| FsError::io(Operation::Read, &path, error);
            let len = usize::try_from(file.metadata()?.len()).unwrap_or(usize::MAX);
            let Some(start) = len.checked_sub(N) else {
                return Ok(Tail::Foreign);
            };
            let mut trailer = [0; N];
            file.seek(SeekFrom::Start(start as u64)).map_err(failed)?;
            file.read_exact(&mut trailer).map_err(failed)?;
            let Some(section) = span(len, trailer).filter(|section| section.end <= start) else {
                return Ok(Tail::Foreign);
            };
            // bounded: a section of one cache file, shorter than the file.
            let mut bytes = vec![0; section.len()];
            file.seek(SeekFrom::Start(section.start as u64))
                .map_err(failed)?;
            file.read_exact(&mut bytes).map_err(failed)?;
            Ok(Tail::Read(bytes))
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

/// A section located by a cache file's trailer.
pub(crate) enum Tail {
    /// The file does not exist.
    Absent,
    /// The file's trailer locates no section: it is not such a file.
    Foreign,
    /// The section's bytes, unchecked.
    Read(Vec<u8>),
}
