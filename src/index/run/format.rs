//! Byte layout of a sealed run file.
//!
//! ```text
//! magic (8) | version u32 LE
//! record*   : len u32 LE | CBOR(IndexKey)
//! sample*   : offset u64 LE | len u32 LE | CBOR(IndexKey)   (every SPARSE_STRIDE-th record)
//! footer    : records_end u64 | samples u64 | records u64 | magic (8)
//! ```
use super::super::IndexCodecError;
use crate::index::IndexKey;

pub(super) const MAGIC: [u8; 8] = *b"ORMQIDX\0";
pub(super) const HEADER_LEN: u64 = 12;
pub(super) const FOOTER_LEN: u64 = 64;
/// One sample is kept for this many records: seeks scan at most this many.
pub(super) const SPARSE_STRIDE: u64 = 64;
/// Upper bound of one encoded record, refusing corrupt length prefixes.
pub(super) const MAX_RECORD_BYTES: u32 = 64 << 20;

/// Version of the sealed index layout and its key semantics.
///
/// Part of every cache key: any change to the layout, the key order or the
/// set of stored entries (version 2 keys by graph, rank and subject, with
/// an ontology header rank) must
/// bump it so stale cached indexes are never read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IndexFormatVersion(u32);

impl IndexFormatVersion {
    /// The layout written by this crate.
    pub const CURRENT: Self = Self(3);

    /// The numeric version.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    pub(super) fn header(self) -> [u8; HEADER_LEN as usize] {
        let mut bytes = [0; HEADER_LEN as usize];
        bytes[..8].copy_from_slice(&MAGIC);
        bytes[8..].copy_from_slice(&self.0.to_le_bytes());
        bytes
    }
}

pub(super) fn encode(key: &IndexKey) -> Result<Vec<u8>, IndexCodecError> {
    let mut bytes = vec![0; 4];
    ciborium::into_writer(key, &mut bytes)
        .map_err(|error| IndexCodecError::Encode(error.to_string()))?;
    let len = u32::try_from(bytes.len() - 4)
        .ok()
        .filter(|len| *len <= MAX_RECORD_BYTES)
        .ok_or_else(|| IndexCodecError::Encode("index record too large".to_owned()))?;
    bytes[..4].copy_from_slice(&len.to_le_bytes());
    Ok(bytes)
}

pub(super) fn decode(bytes: &[u8]) -> Result<IndexKey, IndexCodecError> {
    ciborium::from_reader(bytes).map_err(|error| IndexCodecError::Decode(error.to_string()))
}

/// Trailing totals of a run file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Footer {
    pub records_end: u64,
    pub samples: u64,
    pub records: u64,
    /// BLAKE3 of every byte before the footer. A run is written without
    /// a sync (it is derived and rebuildable); the digest is how a reader
    /// knows a run survived intact.
    pub digest: [u8; 32],
}

impl Footer {
    pub(super) fn bytes(self) -> [u8; FOOTER_LEN as usize] {
        let mut bytes = [0; FOOTER_LEN as usize];
        bytes[..8].copy_from_slice(&self.records_end.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.samples.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.records.to_le_bytes());
        bytes[24..56].copy_from_slice(&self.digest);
        bytes[56..].copy_from_slice(&MAGIC);
        bytes
    }

    pub(super) fn parse(bytes: &[u8; FOOTER_LEN as usize]) -> Option<Self> {
        let word = |at: usize| -> Option<u64> {
            Some(u64::from_le_bytes(bytes[at..at + 8].try_into().ok()?))
        };
        (bytes[56..] == MAGIC).then_some(())?;
        Some(Self {
            records_end: word(0)?,
            samples: word(8)?,
            records: word(16)?,
            digest: bytes[24..56].try_into().ok()?,
        })
    }
}
