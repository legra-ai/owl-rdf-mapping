//! Typed file attributes that take part in an input fingerprint.
use std::fs::Metadata;

/// Length of the input in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileSize(pub u64);

impl FileSize {
    /// The size recorded in `metadata`.
    #[must_use]
    pub fn of(metadata: &Metadata) -> Self {
        Self(metadata.len())
    }
}

impl FileTimes {
    /// The times recorded in `metadata`: Unix mtime and ctime, or the
    /// modification and creation times elsewhere.
    #[must_use]
    pub fn of(metadata: &Metadata) -> Self {
        platform::times(metadata)
    }
}

impl FileIdentity {
    /// Device and inode recorded in `metadata`; zero where the platform
    /// exposes no stable identity (the canonical path stands in).
    #[must_use]
    pub fn of(metadata: &Metadata) -> Self {
        platform::identity(metadata)
    }
}

impl FileSecurity {
    /// Owner, group and mode recorded in `metadata`; the read-only flag
    /// where the platform has no Unix ownership.
    #[must_use]
    pub fn of(metadata: &Metadata) -> Self {
        platform::security(metadata)
    }
}

/// Modification and status-change times, in nanoseconds where the platform
/// records them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileTimes {
    /// Last content modification.
    pub modified_ns: i128,
    /// Last status change (Unix ctime) or creation time (Windows).
    pub changed_ns: i128,
}

/// Device and inode, or the platform's equivalent file identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileIdentity {
    /// Device or volume.
    pub device: u64,
    /// Inode or file index.
    pub inode: u64,
}

/// Ownership and permission bits, or the platform's equivalent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileSecurity {
    /// Owner user id.
    pub owner: u32,
    /// Owner group id.
    pub group: u32,
    /// Mode bits, or file attributes on Windows.
    pub mode: u32,
}

#[cfg(unix)]
mod platform {
    use std::fs::Metadata;
    use std::os::unix::fs::MetadataExt;

    use super::{FileIdentity, FileSecurity, FileTimes};

    pub(super) fn times(metadata: &Metadata) -> FileTimes {
        let nanos = |secs: i64, nsec: i64| i128::from(secs) * 1_000_000_000 + i128::from(nsec);
        FileTimes {
            modified_ns: nanos(metadata.mtime(), metadata.mtime_nsec()),
            changed_ns: nanos(metadata.ctime(), metadata.ctime_nsec()),
        }
    }

    pub(super) fn identity(metadata: &Metadata) -> FileIdentity {
        FileIdentity {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }

    pub(super) fn security(metadata: &Metadata) -> FileSecurity {
        FileSecurity {
            owner: metadata.uid(),
            group: metadata.gid(),
            mode: metadata.mode(),
        }
    }
}

#[cfg(not(unix))]
mod platform {
    use std::fs::Metadata;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{FileIdentity, FileSecurity, FileTimes};

    fn nanos(time: std::io::Result<SystemTime>) -> i128 {
        time.ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(-1, |since| since.as_nanos() as i128)
    }

    pub(super) fn times(metadata: &Metadata) -> FileTimes {
        FileTimes {
            modified_ns: nanos(metadata.modified()),
            changed_ns: nanos(metadata.created()),
        }
    }

    pub(super) fn identity(_metadata: &Metadata) -> FileIdentity {
        FileIdentity {
            device: 0,
            inode: 0,
        }
    }

    pub(super) fn security(metadata: &Metadata) -> FileSecurity {
        FileSecurity {
            owner: 0,
            group: 0,
            mode: u32::from(metadata.permissions().readonly()),
        }
    }
}
