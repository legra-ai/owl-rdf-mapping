//! The left-over rows held in memory at a time.
use std::collections::VecDeque;

use hashbrown::HashMap;

use super::TripleIdentity;
use super::spilled::SpilledRow;

/// A bounded run of consecutive left-over rows with a consumed flag each,
/// so a mark made while the rows wait is seen before they are served.
#[derive(Debug, Default)]
pub(super) struct Window {
    // bounded: rows charged against `LeftoverBudget::window_bytes`.
    rows: VecDeque<SpilledRow>,
    // bounded: one flag per row of `rows`.
    marked: HashMap<TripleIdentity, bool>,
    bytes: usize,
}

impl Window {
    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Bytes of the rows held.
    pub(super) const fn bytes(&self) -> usize {
        self.bytes
    }

    /// Whether a row of `bytes` fits beside the rows held under `budget`.
    pub(super) fn fits(&self, bytes: usize, budget: usize) -> bool {
        self.bytes
            .checked_add(bytes)
            .is_some_and(|sum| sum <= budget)
    }

    /// Hold `row`, unmarked.
    pub(super) fn admit(&mut self, row: SpilledRow) {
        self.bytes = self.bytes.saturating_add(row.retained_bytes());
        self.marked.entry(row.identity()).or_insert(false);
        self.rows.push_back(row);
    }

    /// Flag the row of `identity` consumed, when it is held.
    pub(super) fn mark(&mut self, identity: TripleIdentity) {
        if let Some(flag) = self.marked.get_mut(&identity) {
            *flag = true;
        }
    }

    /// The next held row not flagged consumed, dropping flagged ones.
    pub(super) fn next_unmarked(&mut self) -> Option<SpilledRow> {
        while let Some(row) = self.rows.pop_front() {
            self.bytes = self.bytes.saturating_sub(row.retained_bytes());
            let marked = self.marked.get(&row.identity()).copied().unwrap_or(false);
            if self.rows.is_empty() {
                self.marked.clear();
            }
            if !marked {
                return Some(row);
            }
        }
        None
    }
}
