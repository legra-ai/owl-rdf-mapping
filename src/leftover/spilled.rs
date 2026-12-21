//! One scanned triple as the sorts carry it, and as a window holds it.
use serde::{Deserialize, Serialize};

use super::TripleIdentity;
use crate::Row;

/// Where a scanned triple lies in the row log, under its identity. Offsets
/// grow with the scan, so sorting by offset restores scan order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct RowRef {
    identity: TripleIdentity,
    offset: u64,
    len: u32,
}

impl RowRef {
    /// Bytes charged per held row beside its encoded terms: the row
    /// itself, its string headers and its place in a window's flags.
    const OVERHEAD: usize = 256;

    pub(super) const fn new(identity: TripleIdentity, offset: u64, len: u32) -> Self {
        Self {
            identity,
            offset,
            len,
        }
    }

    pub(super) const fn identity(&self) -> TripleIdentity {
        self.identity
    }

    pub(super) const fn offset(&self) -> u64 {
        self.offset
    }

    pub(super) const fn len(&self) -> u32 {
        self.len
    }

    /// The bytes the row retains once read back: its encoded terms plus
    /// [`Self::OVERHEAD`].
    pub(super) const fn retained_bytes(&self) -> usize {
        Self::OVERHEAD.saturating_add(self.len as usize)
    }
}

/// A left-over row read back from the log.
#[derive(Debug)]
pub(super) struct LeftoverRow {
    pub(super) reference: RowRef,
    pub(super) row: Row<'static>,
}
