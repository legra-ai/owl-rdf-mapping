//! A cheap fingerprint of an input file: metadata plus its first and last bytes.
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use async_fs_io::{AsyncFile, BlockingFile, FsError, Operation};

use super::{CacheError, FileIdentity, FileSecurity, FileSize, FileTimes};

/// An input path with symbolic links and relative components resolved.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CanonicalPath(PathBuf);

impl CanonicalPath {
    /// Resolve `path`.
    ///
    /// # Errors
    /// Returns the filesystem failure.
    pub async fn of(path: &Path) -> Result<Self, CacheError> {
        Ok(Self(async_fs_io::canonicalize(path).await?))
    }

    /// The resolved path.
    #[must_use]
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

/// The first and last bytes of an input, at most [`EdgeBytes::SPAN`] each.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EdgeBytes {
    head: Vec<u8>,
    tail: Vec<u8>,
}

impl EdgeBytes {
    /// Bytes sampled at each end.
    pub const SPAN: u64 = 1000;

    /// Sample both ends of an open file whose length is `size`.
    fn sample(file: &mut BlockingFile, path: &Path, size: FileSize) -> Result<Self, FsError> {
        let span = size.0.min(Self::SPAN);
        let head = Self::read(file, path, 0, span)?;
        let tail = Self::read(file, path, size.0 - span, span)?;
        Ok(Self { head, tail })
    }

    fn read(
        file: &mut BlockingFile,
        path: &Path,
        start: u64,
        span: u64,
    ) -> Result<Vec<u8>, FsError> {
        let failed = |error| FsError::io(Operation::Read, path, error);
        file.seek(SeekFrom::Start(start)).map_err(failed)?;
        // bounded: at most SPAN bytes.
        let mut bytes = vec![0; usize::try_from(span).unwrap_or(0)];
        file.read_exact(&mut bytes).map_err(failed)?;
        Ok(bytes)
    }

    /// The leading bytes.
    #[must_use]
    pub fn head(&self) -> &[u8] {
        &self.head
    }

    /// The trailing bytes.
    #[must_use]
    pub fn tail(&self) -> &[u8] {
        &self.tail
    }
}

/// Everything a cache key is derived from for one input file. It never
/// hashes the whole input: a change that keeps size, times, identity,
/// ownership and both edges is not detected, by design.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InputFingerprint {
    /// Resolved path.
    pub path: CanonicalPath,
    /// Length.
    pub size: FileSize,
    /// Modification and change times.
    pub times: FileTimes,
    /// Device and inode.
    pub identity: FileIdentity,
    /// Ownership and mode.
    pub security: FileSecurity,
    /// First and last bytes.
    pub edges: EdgeBytes,
}

impl InputFingerprint {
    /// Fingerprint the file at `path`.
    ///
    /// # Errors
    /// Returns filesystem failures.
    pub async fn of(path: &Path) -> Result<Self, CacheError> {
        let path = CanonicalPath::of(path).await?;
        let file = AsyncFile::open(path.as_path()).await?;
        let sampled = path.as_path().to_owned();
        // One blocking job reads the descriptor's metadata and both ends.
        let (metadata, edges) = file
            .with_blocking_io(move |file| {
                let metadata = file.metadata()?;
                let edges = EdgeBytes::sample(file, &sampled, FileSize::of(&metadata))?;
                Ok::<_, FsError>((metadata, edges))
            })
            .await?;
        Ok(Self {
            edges,
            size: FileSize::of(&metadata),
            times: FileTimes::of(&metadata),
            identity: FileIdentity::of(&metadata),
            security: FileSecurity::of(&metadata),
            path,
        })
    }
}
