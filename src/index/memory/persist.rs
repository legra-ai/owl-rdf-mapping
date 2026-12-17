//! A compact binary image of a sealed in-memory index.
//!
//! Layout: magic (8) | four term tables (graphs, subjects, predicates,
//! objects), each `count u32 | (len u32 | CBOR term)*` in id order | `keys u64
//! | key*` of 18 bytes each | BLAKE3 digest (32) of everything before it.
//! Each distinct term is decoded once when loaded; keys are read as they
//! are, already sorted. An image is derived data: it is not synced, and a
//! torn or altered one fails its digest.
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::encoded::EncodedValues;
use super::interner::{Interner, TermId};
use super::terms::{CompactKey, Terms};
use crate::index::{EdgeClass, IndexCodecError, PhaseRank};

const MAGIC: [u8; 8] = *b"ORMMIX1\0";
const KEY_BYTES: usize = 18;

/// The checked binary image of a sealed in-memory index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryIndexImage(Vec<u8>);

impl MemoryIndexImage {
    /// The image bytes, digest included.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The image bytes, digest included.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

/// Appends the image of an index to a byte buffer.
pub(super) struct ImageWriter {
    // bounded: the image of one index that fits in memory.
    bytes: Vec<u8>,
}

impl ImageWriter {
    pub(super) fn new() -> Self {
        Self {
            bytes: MAGIC.to_vec(),
        }
    }

    pub(super) fn table<T: Serialize + std::hash::Hash + Eq>(
        &mut self,
        interner: &Interner<T>,
    ) -> Result<(), IndexCodecError> {
        let values = interner.values();
        self.u32(values.len())?;
        for value in values {
            let at = self.bytes.len();
            self.bytes.extend_from_slice(&[0; 4]);
            ciborium::into_writer(value, &mut self.bytes)
                .map_err(|error| IndexCodecError::Encode(error.to_string()))?;
            let len = u32::try_from(self.bytes.len() - at - 4)
                .map_err(|_| IndexCodecError::Encode("term longer than 4 GiB".into()))?;
            self.bytes[at..at + 4].copy_from_slice(&len.to_le_bytes());
        }
        Ok(())
    }

    /// Append a table of values already encoded in sorted order.
    pub(super) fn encoded(&mut self, values: &EncodedValues) -> Result<(), IndexCodecError> {
        let sorted = values.sorted();
        self.u32(sorted.len())?;
        for encoding in sorted {
            self.u32(encoding.len())?;
            self.bytes.extend_from_slice(encoding);
        }
        Ok(())
    }

    pub(super) fn keys(&mut self, keys: &[CompactKey]) {
        self.bytes
            .extend_from_slice(&(keys.len() as u64).to_le_bytes());
        self.bytes.reserve(keys.len() * KEY_BYTES);
        for key in keys {
            key.write(&mut self.bytes);
        }
    }

    pub(super) fn finish(mut self) -> MemoryIndexImage {
        let digest = blake3::hash(&self.bytes);
        self.bytes.extend_from_slice(digest.as_bytes());
        MemoryIndexImage(self.bytes)
    }

    fn u32(&mut self, value: usize) -> Result<(), IndexCodecError> {
        let value = u32::try_from(value)
            .map_err(|_| IndexCodecError::Encode("more than 2^32 terms".into()))?;
        self.bytes.extend_from_slice(&value.to_le_bytes());
        Ok(())
    }
}

/// Reads an image whose digest was checked.
pub(super) struct ImageReader<'a> {
    bytes: &'a [u8],
}

impl<'a> ImageReader<'a> {
    /// Check the magic and the digest; the reader covers the body.
    pub(super) fn open(image: &'a [u8]) -> Result<Self, IndexCodecError> {
        let corrupt = |what: &str| IndexCodecError::Decode(format!("memory index image: {what}"));
        let body_len = image
            .len()
            .checked_sub(blake3::OUT_LEN)
            .ok_or_else(|| corrupt("truncated"))?;
        let (body, stored) = image.split_at(body_len);
        let stored: [u8; blake3::OUT_LEN] = stored.try_into().map_err(|_| corrupt("digest"))?;
        if blake3::hash(body) != blake3::Hash::from_bytes(stored) {
            return Err(corrupt("digest mismatch"));
        }
        let rest = body.strip_prefix(&MAGIC).ok_or_else(|| corrupt("magic"))?;
        Ok(Self { bytes: rest })
    }

    pub(super) fn table<T: DeserializeOwned + std::hash::Hash + Eq + Serialize>(
        &mut self,
    ) -> Result<Interner<T>, IndexCodecError> {
        let count = self.u32()? as usize;
        // bounded: one value per stored term, each read from the checked image.
        let mut values = Vec::with_capacity(count.min(self.bytes.len() / 4));
        for _ in 0..count {
            let len = self.u32()? as usize;
            let encoded = self.take(len)?;
            values.push(
                ciborium::from_reader(encoded)
                    .map_err(|error| IndexCodecError::Decode(error.to_string()))?,
            );
        }
        Interner::from_sealed(values)
    }

    pub(super) fn keys(&mut self, terms: &Terms) -> Result<Vec<CompactKey>, IndexCodecError> {
        let count = u64::from_le_bytes(self.take(8)?.try_into().expect("eight bytes"));
        let count = usize::try_from(count)
            .ok()
            .filter(|count| count.saturating_mul(KEY_BYTES) == self.bytes.len())
            .ok_or_else(|| IndexCodecError::Decode("memory index image: key count".into()))?;
        // bounded: the keys of the checked image.
        let mut keys = Vec::with_capacity(count);
        for chunk in self.bytes.as_chunks::<KEY_BYTES>().0 {
            let key = CompactKey::read(chunk)?;
            if !terms.holds(&key) {
                return Err(IndexCodecError::Decode(
                    "memory index image: term id".into(),
                ));
            }
            keys.push(key);
        }
        if !keys.is_sorted_by(|left, right| left < right) {
            return Err(IndexCodecError::Decode(
                "memory index image: key order".into(),
            ));
        }
        Ok(keys)
    }

    fn u32(&mut self) -> Result<u32, IndexCodecError> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("four bytes"),
        ))
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], IndexCodecError> {
        if len > self.bytes.len() {
            return Err(IndexCodecError::Decode(
                "memory index image: truncated".into(),
            ));
        }
        let (head, rest) = self.bytes.split_at(len);
        self.bytes = rest;
        Ok(head)
    }
}

impl CompactKey {
    fn write(&self, bytes: &mut Vec<u8>) {
        bytes.extend_from_slice(&self.graph.to_bits().to_le_bytes());
        bytes.push(self.rank.to_byte());
        bytes.extend_from_slice(&self.subject.to_bits().to_le_bytes());
        bytes.push(self.class.to_byte());
        bytes.extend_from_slice(&self.first.to_bits().to_le_bytes());
        bytes.extend_from_slice(&self.second.to_bits().to_le_bytes());
    }

    fn read(bytes: &[u8; KEY_BYTES]) -> Result<Self, IndexCodecError> {
        let id = |at: usize| {
            TermId::from_bits(u32::from_le_bytes(
                bytes[at..at + 4].try_into().expect("four bytes"),
            ))
        };
        let invalid = || IndexCodecError::Decode("memory index image: key tag".into());
        Ok(Self {
            graph: id(0),
            rank: PhaseRank::from_byte(bytes[4]).ok_or_else(invalid)?,
            subject: id(5),
            class: EdgeClass::from_byte(bytes[9]).ok_or_else(invalid)?,
            first: id(10),
            second: id(14),
        })
    }
}
