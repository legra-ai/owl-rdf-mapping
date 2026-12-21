//! What the reverse mapping consumed of one indexed graph.
use std::sync::{Mutex, PoisonError};

use crate::index::EntryOrdinal;

/// The ordinals the current item's decode was served, and the ordinal of
/// the scan's latest row.
#[derive(Debug, Default)]
pub(super) struct Consumption {
    /// `Some` while an item records.
    // bounded: rows one item's decode pulls, each charged to its budget
    // (`Limits::max_triples`).
    recording: Mutex<Option<Vec<EntryOrdinal>>>,
    scanned: Mutex<Option<EntryOrdinal>>,
    held: Mutex<Option<EntryOrdinal>>,
}

impl Consumption {
    pub(super) fn begin(&self) {
        *self
            .recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Vec::new());
    }

    /// Stop recording; the recorded ordinals.
    pub(super) fn end(&self) -> Vec<EntryOrdinal> {
        self.recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .unwrap_or_default()
    }

    /// How many rows the current item has recorded.
    pub(super) fn recorded(&self) -> usize {
        self.recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map_or(0, Vec::len)
    }

    /// Forget what the current item recorded after its first `recorded` rows.
    pub(super) fn forget_from(&self, recorded: usize) {
        if let Some(rows) = self
            .recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            rows.truncate(recorded);
        }
    }

    /// A row served at `ordinal` by a seek.
    pub(super) fn served(&self, ordinal: EntryOrdinal) {
        if let Some(recorded) = self
            .recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            recorded.push(ordinal);
        }
    }

    /// A row served at `ordinal` by the full scan.
    pub(super) fn scanned(&self, ordinal: EntryOrdinal) {
        *self.scanned.lock().unwrap_or_else(PoisonError::into_inner) = Some(ordinal);
    }

    /// Hold the scan's latest row as the current item's main row.
    pub(super) fn hold(&self) {
        let scanned = *self.scanned.lock().unwrap_or_else(PoisonError::into_inner);
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = scanned;
    }

    /// The ordinal of the held row.
    pub(super) fn held(&self) -> Option<EntryOrdinal> {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
