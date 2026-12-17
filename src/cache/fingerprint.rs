//! A cheap fingerprint of an input file: metadata plus its first and last bytes.
use std::io::SeekFrom;
use std::path::{Path, PathBuf};

use async_fs_io::AsyncFile;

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

    async fn of(path: &Path, size: FileSize) -> Result<Self, CacheError> {
        let mut file = AsyncFile::open(path).await?;
        let span = size.0.min(Self::SPAN);
        let head = Self::read(&mut file, 0, span).await?;
        let tail = Self::read(&mut file, size.0 - span, span).await?;
        Ok(Self { head, tail })
    }

    async fn read(file: &mut AsyncFile, start: u64, span: u64) -> Result<Vec<u8>, CacheError> {
        file.seek(SeekFrom::Start(start)).await?;
        // bounded: at most SPAN bytes.
        let mut bytes = vec![0; usize::try_from(span).unwrap_or(0)];
        file.read_exact(&mut bytes).await?;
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
        let metadata = async_fs_io::metadata(path.as_path()).await?;
        let size = FileSize::of(&metadata);
        Ok(Self {
            edges: EdgeBytes::of(path.as_path(), size).await?,
            size,
            times: FileTimes::of(&metadata),
            identity: FileIdentity::of(&metadata),
            security: FileSecurity::of(&metadata),
            path,
        })
    }
}
