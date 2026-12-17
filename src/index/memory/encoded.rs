//! The canonical encodings of one interner's values, sorted once.
use serde::Serialize;

use super::interner::TermId;
use crate::index::IndexCodecError;

/// Every value of an interner encoded once as canonical CBOR, with the id
/// order that sorts the encodings.
///
/// Sealing renumbers ids into this order, and an index image stores the
/// encodings in it, so one encoding pass serves both.
pub(super) struct EncodedValues {
    // bounded: one encoding per distinct value of an index known to fit in memory.
    arena: Vec<u8>,
    // bounded: one span per distinct value.
    spans: Vec<(u32, u32)>,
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
        Ok(Self {
            arena,
            spans,
            order,
        })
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

    /// The encodings in sorted order.
    pub(super) fn sorted(&self) -> impl ExactSizeIterator<Item = &[u8]> {
        self.order
            .iter()
            .map(|id| Self::slice(&self.arena, &self.spans, *id))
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
