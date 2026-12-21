//! One scanned triple as the sorts carry it.
use iri_rfc3987::Iri;
use rdf_structural_model::{Subject, Term, Triple};
use serde::{Deserialize, Serialize};

use super::TripleIdentity;
use crate::Row;
use crate::bounded::{blank_bytes, literal_bytes};
use crate::index::IndexCodecError;

/// A triple with its identity and its place in the document scan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct SpilledRow {
    identity: TripleIdentity,
    position: u64,
    subject: Subject,
    predicate: Iri<String>,
    object: Term,
}

impl SpilledRow {
    /// Bytes charged per row beside its term content: the row itself, its
    /// string headers and its place in a window's lookup table.
    const OVERHEAD: usize = 256;

    /// The row the scan served at `position`.
    pub(super) fn of(row: &Row<'_>, position: u64) -> Result<Self, IndexCodecError> {
        Ok(Self {
            identity: TripleIdentity::of(row)?,
            position,
            subject: row.subject().clone(),
            predicate: row.predicate().clone(),
            object: row.object().clone(),
        })
    }

    pub(super) const fn identity(&self) -> TripleIdentity {
        self.identity
    }

    pub(super) const fn position(&self) -> u64 {
        self.position
    }

    /// The bytes this row retains: its term content plus
    /// [`Self::OVERHEAD`].
    pub(super) fn retained_bytes(&self) -> usize {
        let subject = match &self.subject {
            Subject::Iri(value) => value.as_str().len(),
            Subject::BlankNode(value) => blank_bytes(value).unwrap_or(usize::MAX),
            Subject::Extension(never) => match *never {},
        };
        let object = match &self.object {
            Term::Iri(value) => value.as_str().len(),
            Term::BlankNode(value) => blank_bytes(value).unwrap_or(usize::MAX),
            Term::Literal(value) => literal_bytes(value).unwrap_or(usize::MAX),
            // A triple term is refused by the mapper; charge its frame.
            Term::Triple(_) => Self::OVERHEAD,
            Term::Extension(never) => match *never {},
        };
        Self::OVERHEAD
            .saturating_add(subject)
            .saturating_add(self.predicate.as_str().len())
            .saturating_add(object)
    }

    /// The row to serve, owning its triple.
    pub(super) fn into_row(self) -> Row<'static> {
        Row::shared(Triple::new(self.subject, self.predicate, self.object))
    }
}
