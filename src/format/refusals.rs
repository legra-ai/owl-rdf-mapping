//! What to do when the RDF mapping refuses a candidate axiom.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
};

use super::RefusalObserver;

/// The mapping offers itself every statement that may be the main triple of an
/// axiom, and refuses structures that it does not support or that lack a
/// declaration. This decides what a refusal does.
///
/// An axiom that needs more than the [`Limits`](crate::Limits) allow is not a
/// refusal: it may be valid. It always ends the document's stream with an error
/// of the kind [`Limit`](owl_structural_model::FormatErrorKind::Limit); it is
/// never skipped, counted or observed.
#[derive(Debug, Clone, Default)]
pub enum MappingRefusals {
    /// A refusal ends the document's stream with an error of the kind
    /// [`Refused`](owl_structural_model::FormatErrorKind::Refused).
    #[default]
    Fail,
    /// Refused candidates are counted by kind in the tally and skipped.
    Skip(RefusalTally),
    /// Every refused statement is handed to the observer, with its document,
    /// the statement itself and the reason, and is then skipped.
    Observe(Arc<dyn RefusalObserver>),
}

/// Counts of skipped refusals by kind, shared by every clone.
#[derive(Debug, Clone, Default)]
pub struct RefusalTally {
    // bounded: one row per refusal kind, a fixed set of mapper messages.
    counts: Arc<Mutex<BTreeMap<String, u64>>>,
}

impl RefusalTally {
    /// Count one refusal of `kind`.
    pub fn count(&self, kind: &str) {
        let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        *counts.entry(kind.to_owned()).or_default() += 1;
    }

    /// Refusals by kind.
    #[must_use]
    pub fn by_kind(&self) -> BTreeMap<String, u64> {
        self.counts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// All refusals.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.by_kind().values().sum()
    }
}
