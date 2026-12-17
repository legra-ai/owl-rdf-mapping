//! The canonical order of one interner's values, found by sorting their
//! encodings once.
use serde::Serialize;

use super::interner::TermId;
use crate::index::IndexCodecError;

/// The id order that sorts the canonical CBOR encodings of an interner's
/// values, each value encoded once.
///
/// Sealing renumbers ids into this order, and an index image stores the
/// values in it.
pub(super) struct EncodedValues {
    /// Old ids in sorted encoding order.
    // bounded: one id per distinct value.
    order: Vec<TermId>,
}

impl EncodedValues {
    /// Encode `values` and sort their ids by encoding.
    pub(super) fn of<T: Serialize>(values: &[T]) -> Result<Self, IndexCodecError> {
        let mut arena = Vec::new();
        let mut spans = Vec::with_capacity(values.len());
        for value in values {
            let start = Self::offset(arena.len())?;
            ciborium::into_writer(value, &mut arena)
                .map_err(|error| IndexCodecError::Encode(error.to_string()))?;
            spans.push((start, Self::offset(arena.len())?));
        }
        let mut order: Vec<TermId> = (0..values.len())
            .map(|id| TermId::from_bits(id as u32))
            .collect();
        order.sort_unstable_by(|left, right| {
            Self::slice(&arena, &spans, *left).cmp(Self::slice(&arena, &spans, *right))
        });
        Ok(Self { order })
    }

    fn offset(length: usize) -> Result<u32, IndexCodecError> {
        u32::try_from(length)
            .map_err(|_| IndexCodecError::Encode("term table longer than 4 GiB".into()))
    }

    fn slice<'a>(arena: &'a [u8], spans: &[(u32, u32)], id: TermId) -> &'a [u8] {
        let (start, end) = spans[id.to_bits() as usize];
        &arena[start as usize..end as usize]
    }

    /// Old ids in sorted order: the value at `order()[new]` gets id `new`.
    pub(super) fn order(&self) -> &[TermId] {
        &self.order
    }

    /// The map from old ids to sorted ids.
    pub(super) fn renumbering(&self) -> Renumbering {
        let mut renumbered = vec![TermId::NONE; self.order.len()];
        for (new, old) in self.order.iter().enumerate() {
            renumbered[old.to_bits() as usize] = TermId::from_bits(new as u32);
        }
        Renumbering(renumbered)
    }
}

/// Old id to new id after sealing.
pub(super) struct Renumbering(Vec<TermId>);

impl Renumbering {
    /// The new id of `old`; [`TermId::NONE`] stays absent.
    pub(super) fn apply(&self, old: TermId) -> TermId {
        if old == TermId::NONE {
            old
        } else {
            self.0[old.to_bits() as usize]
        }
    }
}
