//! What a whole-document read consumed of its graph, and what that proves.
use std::future::Future;

use crate::{CancellationToken, RdfRead};

/// What a finished whole-document read proves about the triples no item
/// consumed. Implemented by [`Complete`] and [`LeftoversUnchecked`] only.
pub trait Coverage: sealed::Attested + Send {}

/// Every triple of the document was mapped into an item or reported as a
/// refused entry: none was dropped. Mapping §3 admits a graph as OWL 2 DL
/// only when no triple is left over, so a read with this coverage and no
/// refused entry mapped the document completely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Complete(());

/// Left-over triples were not looked for: triples that belong to no item
/// (a dangling class expression, an orphan list cell, a reification
/// descriptor without its main triple) were dropped without a report. A
/// read with this coverage never proves that a document mapped completely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeftoversUnchecked(());

impl Coverage for Complete {}
impl Coverage for LeftoversUnchecked {}

mod sealed {
    /// Made by the document reader alone, once its stream has ended.
    pub trait Attested: Sized {
        fn attest() -> Self;
    }

    impl Attested for super::Complete {
        fn attest() -> Self {
            Self(())
        }
    }

    impl Attested for super::LeftoversUnchecked {
        fn attest() -> Self {
            Self(())
        }
    }
}

pub(crate) use sealed::Attested;

/// The recorded rows of the item being decoded, as the decoder sees them:
/// it reads the rows of a candidate and gives them back when the candidate
/// is not part of its item.
pub(crate) trait Recording: Sync {
    fn recorded(&self) -> usize;
    fn forget_from(&self, recorded: usize);
}

impl<R: ConsumptionRead> Recording for R {
    fn recorded(&self) -> usize {
        ConsumptionRead::recorded(self)
    }

    fn forget_from(&self, recorded: usize) {
        self.forget_recorded_from(recorded);
    }
}

/// An [`RdfRead`] that also knows which of its triples a whole-document
/// read consumed, so the read can report every triple left over.
///
/// [`crate::index::IndexedGraph`] keeps one mark per index entry.
/// [`crate::TrackedGraph`] adds bounded, spill-backed tracking to any
/// [`RdfRead`]. [`crate::WithoutLeftoverDetection`] is the explicit way to
/// read without it; its coverage is [`LeftoversUnchecked`].
///
/// An implementation of its own names [`Complete`] as its coverage only
/// when [`Self::unconsumed`] really streams every triple never marked.
pub trait ConsumptionRead: RdfRead {
    /// What a finished read over this graph proves.
    type Coverage: Coverage;

    /// The one scan of the whole graph the document reader walks to select
    /// main triples: every triple once, like the empty pattern. The latest
    /// row it served is the one [`Self::hold_scanned`] holds.
    fn scan(
        &self,
        max_term_bytes: usize,
    ) -> impl Future<Output = Result<Self::Cursor<'_>, Self::Error>> + Send;

    /// Start recording the rows that subject-bound queries serve from now
    /// on as consumed by one item.
    fn begin_consumption(&self);

    /// Stop recording; mark the recorded rows consumed when `consumed`.
    fn end_consumption(
        &self,
        consumed: bool,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// How many rows the current item has recorded so far; 0 when no item
    /// records. A checkpoint for [`Self::forget_recorded_from`].
    fn recorded(&self) -> usize;

    /// Forget the rows the current item recorded after its first
    /// `recorded` rows: they were read but turned out to belong to another
    /// item (a reification descriptor of another triple of the same
    /// subject), so this item must not mark them consumed.
    fn forget_recorded_from(&self, recorded: usize);

    /// Hold the latest row of [`Self::scan`] as the current item's main
    /// row, so later scans do not displace it.
    fn hold_scanned(&self);

    /// Mark the held row of the scan consumed.
    fn consume_scanned(&self) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// Every triple not marked consumed so far, each once. Marks made
    /// while the returned cursor is read count: a triple marked before the
    /// cursor reaches it is not served. Finding them may be long work;
    /// an implementation that checks `cancellation` during it fails with
    /// an error of its own, which the reader reports as a cancellation.
    fn unconsumed(
        &self,
        max_term_bytes: usize,
        cancellation: &CancellationToken,
    ) -> impl Future<Output = Result<Self::Cursor<'_>, Self::Error>> + Send;
}
