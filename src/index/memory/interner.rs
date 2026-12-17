//! Per-index term interning with ids renumbered into key order.
use std::hash::{BuildHasher, Hash};

use hashbrown::{DefaultHashBuilder, HashTable};
use serde::Serialize;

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
        // bounded: one encoding per distinct value in one arena, dropped on return.
        let mut arena = Vec::new();
        let mut spans = Vec::with_capacity(self.values.len());
        for value in &self.values {
            let start = arena.len();
            ciborium::into_writer(value, &mut arena)
                .map_err(|error| IndexCodecError::Encode(error.to_string()))?;
            spans.push(start..arena.len());
        }
        let mut order: Vec<usize> = (0..self.values.len()).collect();
        order.sort_unstable_by(|left, right| {
            arena[spans[*left].clone()].cmp(&arena[spans[*right].clone()])
        });
        drop((arena, spans));
        let mut renumbered = vec![TermId::NONE; self.values.len()];
        for (new, old) in order.iter().enumerate() {
            renumbered[*old] = TermId(new as u32);
        }
        let mut slots: Vec<Option<T>> = self.values.drain(..).map(Some).collect();
        self.values = order
            .iter()
            .map(|old| slots[*old].take().expect("each old id is placed once"))
            .collect();
        let (values, hasher) = (&self.values, &self.hasher);
        self.table.clear();
        for (index, value) in values.iter().enumerate() {
            let id = TermId(index as u32);
            self.table.insert_unique(hasher.hash_one(value), id, |id| {
                hasher.hash_one(&values[id.index()])
            });
        }
        Ok(Renumbering(renumbered))
    }
}

/// Old id to new id after [`Interner::seal`].
pub(super) struct Renumbering(Vec<TermId>);

impl Renumbering {
    /// The new id of `old`; [`TermId::NONE`] stays absent.
    pub(super) fn apply(&self, old: TermId) -> TermId {
        if old == TermId::NONE {
            old
        } else {
            self.0[old.index()]
        }
    }
}
