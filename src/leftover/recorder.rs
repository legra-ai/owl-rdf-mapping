//! What the item being decoded was served, by identity.
use std::sync::{Mutex, PoisonError};

use super::TripleIdentity;

/// The identities the current item's decode was served, and the identity
/// of the document scan's latest row.
#[derive(Debug, Default)]
pub(super) struct Recorder {
    /// `Some` while an item records.
    // bounded: rows one item's decode pulls, each charged to its budget
    // (`Limits::max_triples`).
    recording: Mutex<Option<Vec<TripleIdentity>>>,
    scanned: Mutex<Option<TripleIdentity>>,
    held: Mutex<Option<TripleIdentity>>,
}

impl Recorder {
    pub(super) fn begin(&self) {
        *self
            .recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Vec::new());
    }

    /// Stop recording; the recorded identities.
    pub(super) fn end(&self) -> Vec<TripleIdentity> {
        self.recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .unwrap_or_default()
    }

    /// Whether an item records.
    pub(super) fn is_recording(&self) -> bool {
        self.recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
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

    /// A row of `identity` served by a subject-bound query.
    pub(super) fn served(&self, identity: TripleIdentity) {
        if let Some(recorded) = self
            .recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            recorded.push(identity);
        }
    }

    /// A row of `identity` served by the document scan.
    pub(super) fn scanned(&self, identity: TripleIdentity) {
        *self.scanned.lock().unwrap_or_else(PoisonError::into_inner) = Some(identity);
    }

    /// Hold the scan's latest row as the current item's main row.
    pub(super) fn hold(&self) {
        let scanned = *self.scanned.lock().unwrap_or_else(PoisonError::into_inner);
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = scanned;
    }

    /// The identity of the held row.
    pub(super) fn held(&self) -> Option<TripleIdentity> {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
