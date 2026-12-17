//! The framing of one document record in the pack file.
use std::time::{SystemTime, UNIX_EPOCH};

use crate::cache::CacheKey;

/// The bytes that open a pack file.
pub(super) const PACK_MAGIC: [u8; 8] = *b"ORMPACK1";

/// The bytes that open every record.
const RECORD_MAGIC: [u8; 8] = *b"ORMREC1\0";

/// The framed fields before the check.
const FIELDS_BYTES: usize = 8 + 32 + 8 + 8 + 8;

/// A record header: magic, key, write time, section lengths and a check.
pub(super) const HEADER_BYTES: usize = FIELDS_BYTES + 8;

/// When a record was written, in nanoseconds since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct WrittenAt(u64);

impl WrittenAt {
    /// The current time.
    pub(super) fn now() -> Self {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Self(u64::try_from(elapsed).unwrap_or(u64::MAX))
    }

    /// The time as a [`SystemTime`].
    pub(super) fn time(self) -> SystemTime {
        UNIX_EPOCH + std::time::Duration::from_nanos(self.0)
    }
}

/// The header of one record: which document it holds, when it was written
/// and how long its declaration table and index image are. A BLAKE3 check
/// over the fields finds a torn or foreign header; each section carries its
/// own digest, checked when it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RecordHeader {
    key: CacheKey,
    written: WrittenAt,
    declarations: u64,
    index: u64,
}

impl RecordHeader {
    /// The header of a record of `key` written now.
    pub(super) fn new(key: CacheKey, declarations: usize, index: usize) -> Self {
        Self {
            key,
            written: WrittenAt::now(),
            declarations: declarations as u64,
            index: index as u64,
        }
    }

    /// The document key.
    pub(super) fn key(&self) -> CacheKey {
        self.key
    }

    /// When the record was written.
    pub(super) fn written(&self) -> WrittenAt {
        self.written
    }

    /// The declaration table's length; it follows the header.
    pub(super) fn declarations_len(&self) -> u64 {
        self.declarations
    }

    /// The record's length, header included.
    pub(super) fn record_len(&self) -> u64 {
        (HEADER_BYTES as u64)
            .saturating_add(self.declarations)
            .saturating_add(self.index)
    }

    /// The framed header.
    pub(super) fn encode(&self) -> [u8; HEADER_BYTES] {
        let mut bytes = [0; HEADER_BYTES];
        let fields = [
            &RECORD_MAGIC[..],
            self.key.as_bytes(),
            &self.written.0.to_le_bytes(),
            &self.declarations.to_le_bytes(),
            &self.index.to_le_bytes(),
        ];
        let mut at = 0;
        for field in fields {
            bytes[at..at + field.len()].copy_from_slice(field);
            at += field.len();
        }
        let check = Self::check(&bytes[..FIELDS_BYTES]);
        bytes[FIELDS_BYTES..].copy_from_slice(&check);
        bytes
    }

    /// The header framed in `bytes`, or `None` when they hold no header.
    pub(super) fn decode(bytes: &[u8; HEADER_BYTES]) -> Option<Self> {
        let (fields, check) = bytes.split_at(FIELDS_BYTES);
        if fields[..8] != RECORD_MAGIC || check != Self::check(fields) {
            return None;
        }
        let word = |at: usize| u64::from_le_bytes(fields[at..at + 8].try_into().expect("8 bytes"));
        Some(Self {
            key: CacheKey::from_bytes(fields[8..40].try_into().expect("32 bytes")),
            written: WrittenAt(word(40)),
            declarations: word(48),
            index: word(56),
        })
    }

    fn check(fields: &[u8]) -> [u8; 8] {
        let digest = blake3::hash(fields);
        digest.as_bytes()[..8].try_into().expect("8 bytes")
    }
}
