//! Per-index term interning with ids renumbered into key order.
use std::hash::{BuildHasher, Hash};

use hashbrown::{DefaultHashBuilder, HashTable};
use serde::Serialize;

use super::encoded::{EncodedValues, Renumbering};
use crate::index::IndexCodecError;

/// The id of one distinct interned value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct TermId(u32);

impl TermId {
    /// An id that names no value, for an absent key component.
    pub(super) const NONE: Self = Self(u32::MAX);

    /// The id as stored.
    pub(super) fn to_bits(self) -> u32 {
        self.0
    }

    /// An id read back from a stored index.
    pub(super) fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    fn index(self) -> usize {
        self.0 as usize
    }

    /// The place of its value in the table.
    #[cfg(feature = "format")]
    pub(super) fn position(self) -> usize {
        self.index()
    }
}

/// Interns distinct values of one key component.
///
/// Every value is stored once. When sealed, ids are renumbered so that id
/// order is the order of the values' canonical CBOR encodings, which is the
/// order [`crate::index::IndexKey`] sorts by: the in-memory index then serves
/// entries in exactly the order a run file does.
#[derive(Debug)]
pub(super) struct Interner<T> {
    // bounded: one value per distinct term of an index known to fit in memory.
    values: Vec<T>,
    table: HashTable<TermId>,
    hasher: DefaultHashBuilder,
}

impl<T> Default for Interner<T> {
    fn default() -> Self {
        Self {
            values: Vec::new(),
            table: HashTable::new(),
            hasher: DefaultHashBuilder::default(),
        }
    }
}

impl<T: Hash + Eq + Serialize> Interner<T> {
    /// The id of `value`, interning it when new.
    pub(super) fn intern(&mut self, value: T) -> Result<TermId, IndexCodecError> {
        let hash = self.hasher.hash_one(&value);
        let values = &self.values;
        if let Some(id) = self.table.find(hash, |id| values[id.index()] == value) {
            return Ok(*id);
        }
        let id = TermId(
            u32::try_from(self.values.len())
                .map_err(|_| IndexCodecError::Encode("more than 2^32 distinct terms".into()))?,
        );
        self.values.push(value);
        let (values, hasher) = (&self.values, &self.hasher);
        self.table
            .insert_unique(hash, id, |id| hasher.hash_one(&values[id.index()]));
        Ok(id)
    }

    /// The id of `value` when interned.
    pub(super) fn find<Q>(&self, value: &Q) -> Option<TermId>
    where
        Q: Hash + ?Sized,
        T: PartialEq<Q>,
    {
        let hash = self.hasher.hash_one(value);
        self.table
            .find(hash, |id| self.values[id.index()] == *value)
            .copied()
    }

    /// An interner over `values` already in sealed order, as loaded from a
    /// stored index.
    pub(super) fn from_sealed(values: Vec<T>) -> Result<Self, IndexCodecError> {
        if u32::try_from(values.len()).is_err() {
            return Err(IndexCodecError::Decode(
                "more than 2^32 distinct terms".into(),
            ));
        }
        let mut interner = Self {
            values,
            ..Self::default()
        };
        let (values, hasher) = (&interner.values, &interner.hasher);
        for (index, value) in values.iter().enumerate() {
            let hash = hasher.hash_one(value);
            if interner
                .table
                .find(hash, |id| values[id.index()] == *value)
                .is_some()
            {
                return Err(IndexCodecError::Decode("a stored term repeats".into()));
            }
            interner
                .table
                .insert_unique(hash, TermId(index as u32), |id| {
                    hasher.hash_one(&values[id.index()])
                });
        }
        Ok(interner)
    }

    /// Every value, in id order.
    pub(super) fn values(&self) -> &[T] {
        &self.values
    }

    /// Whether `id` names a stored value.
    pub(super) fn holds(&self, id: TermId) -> bool {
        id.index() < self.values.len()
    }

    /// The interned value of `id`.
    pub(super) fn get(&self, id: TermId) -> &T {
        &self.values[id.index()]
    }

    /// Renumber ids into canonical encoding order; returns the map from old
    /// to new ids. Each distinct value is encoded once.
    pub(super) fn seal(&mut self) -> Result<Renumbering, IndexCodecError> {
        let encoded = EncodedValues::of(&self.values)?;
        let mut slots: Vec<Option<T>> = self.values.drain(..).map(Some).collect();
        self.values = encoded
            .order()
            .iter()
            .map(|old| {
                slots[old.index()]
                    .take()
                    .expect("each old id is placed once")
            })
            .collect();
        let (values, hasher) = (&self.values, &self.hasher);
        self.table.clear();
        for (index, value) in values.iter().enumerate() {
            let id = TermId(index as u32);
            self.table.insert_unique(hasher.hash_one(value), id, |id| {
                hasher.hash_one(&values[id.index()])
            });
        }
        Ok(encoded.renumbering())
    }

    /// Every value encoded once, in sorted order, without rebuilding this
    /// interner: an index that is only imaged need not be sealed.
    pub(super) fn encode(&self) -> Result<EncodedValues, IndexCodecError> {
        EncodedValues::of(&self.values)
    }
}
