//! BLAKE3 cache keys over input fingerprints.
use super::InputFingerprint;
use crate::index::IndexFormatVersion;

/// The version of this crate, part of every key: any release may change
/// how graphs are indexed or decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MapperVersion(&'static str);

impl MapperVersion {
    /// The running crate version.
    pub const CURRENT: Self = Self(env!("CARGO_PKG_VERSION"));

    /// The version string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

/// Which artifact of an input a key names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CachePurpose {
    /// The sealed quad index run.
    Index,
    /// The declaration table collected from the input.
    Declarations,
    /// The declaration table and in-memory index image of one document.
    Document,
}

impl CachePurpose {
    /// Every purpose, each with its own extension.
    pub const ALL: [Self; 3] = [Self::Index, Self::Declarations, Self::Document];
}

impl CachePurpose {
    fn tag(self) -> &'static str {
        match self {
            Self::Index => "index",
            Self::Declarations => "declarations",
            Self::Document => "document",
        }
    }

    /// File extension of entries of this purpose.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Index => "run",
            Self::Declarations => "decl",
            Self::Document => "doc",
        }
    }
}

/// A 256-bit BLAKE3 cache key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheKey([u8; 32]);

impl CacheKey {
    /// Derive the key of `purpose` for `fingerprint` under the running mapper
    /// and index format versions. Every field is length- or width-delimited.
    #[must_use]
    pub fn derive(fingerprint: &InputFingerprint, purpose: CachePurpose) -> Self {
        let mut hasher = blake3::Hasher::new_derive_key("owl-rdf-mapping cache key v1");
        let mut field = |bytes: &[u8]| {
            hasher.update(&(bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
        };
        field(purpose.tag().as_bytes());
        field(MapperVersion::CURRENT.as_str().as_bytes());
        field(&IndexFormatVersion::CURRENT.get().to_le_bytes());
        field(fingerprint.path.as_path().as_os_str().as_encoded_bytes());
        field(&fingerprint.size.0.to_le_bytes());
        field(&fingerprint.times.modified_ns.to_le_bytes());
        field(&fingerprint.times.changed_ns.to_le_bytes());
        field(&fingerprint.identity.device.to_le_bytes());
        field(&fingerprint.identity.inode.to_le_bytes());
        field(&fingerprint.security.owner.to_le_bytes());
        field(&fingerprint.security.group.to_le_bytes());
        field(&fingerprint.security.mode.to_le_bytes());
        field(fingerprint.edges.head());
        field(fingerprint.edges.tail());
        Self(*hasher.finalize().as_bytes())
    }

    /// The key's bytes.
    pub(super) fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// The key of stored bytes.
    pub(super) fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The cache file name of this key for `purpose`.
    #[must_use]
    pub fn file_name(self, purpose: CachePurpose) -> String {
        let hex: String = self.0.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("{hex}.{}", purpose.extension())
    }
}
