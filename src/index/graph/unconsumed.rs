//! The final pass of a reverse mapping: entries no mapped structure
//! consumed.
use std::ops::Range;

use tokio::sync::Mutex;

use super::IndexedReadError;
use crate::index::{ConsumedMarks, EntryOrdinal, QuadIndex, ServedEdge, ServedEntry};

/// Walks the consumed bits of one graph's ordinal range in order and
/// materializes only the entries left unmarked: one sequential pass over
/// the bits, and an index read per leftover.
pub(super) struct UnconsumedScan<'a, I: QuadIndex + 'a> {
    index: &'a I,
    remaining: Range<u64>,
    /// The graph's marks, read per step so marks made while this scan
    /// runs count; `None` inside when nothing was marked.
    marks: &'a Mutex<Option<ConsumedMarks>>,
}

impl<'a, I: QuadIndex + 'a> UnconsumedScan<'a, I> {
    pub(super) fn new(
        index: &'a I,
        remaining: Range<u64>,
        marks: &'a Mutex<Option<ConsumedMarks>>,
    ) -> Self {
        Self {
            index,
            remaining,
            marks,
        }
    }

    pub(super) async fn next(
        &mut self,
    ) -> Result<Option<ServedEntry<'a>>, IndexedReadError<I::Error>> {
        while let Some(ordinal) = self.next_unmarked().await? {
            self.remaining.start = ordinal.get() + 1;
            let entry = self
                .index
                .entry_at(ordinal)
                .await
                .map_err(IndexedReadError::Index)?;
            let Some(entry) = entry else {
                return Ok(None);
            };
            // A backlink is derived from its descriptor's own triple.
            if !matches!(entry.edge(), ServedEdge::AnnotatedBy(_)) {
                return Ok(Some(entry));
            }
        }
        Ok(None)
    }

    async fn next_unmarked(&mut self) -> Result<Option<EntryOrdinal>, IndexedReadError<I::Error>> {
        if self.remaining.is_empty() {
            return Ok(None);
        }
        let mut marks = self.marks.lock().await;
        match marks.as_mut() {
            Some(marks) => marks
                .next_unmarked(self.remaining.start, self.remaining.end)
                .await
                .map_err(IndexedReadError::Marks),
            None => Ok(Some(EntryOrdinal::new(self.remaining.start))),
        }
    }
}
