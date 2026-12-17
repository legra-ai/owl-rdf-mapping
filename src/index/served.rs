//! Entries as an index serves them: borrowing its interned terms.
use std::borrow::Cow;

use rdf_structural_model::{GraphName, Subject, Term, Triple};

use super::{EntryOrdinal, IndexEdge, IndexEntry, PhaseRank};
use crate::Row;
use crate::encode::{OWL, iri};

/// The edge of a served entry, as the RDF row it states.
#[derive(Debug, Clone)]
pub enum ServedEdge<'a> {
    /// An outgoing edge: the graph triple itself.
    Outgoing(Row<'a>),
    /// A reification backlink: `descriptor owl:annotatedSource subject`.
    AnnotatedBy(Row<'a>),
}

/// One entry served by a [`super::QuadIndex`] at its [`EntryOrdinal`].
///
/// An in-memory index lends the terms it interned for the document; an
/// index that decodes its entries per read shares the decoded triple.
#[derive(Debug, Clone)]
pub struct ServedEntry<'a> {
    graph: Cow<'a, GraphName>,
    rank: PhaseRank,
    edge: ServedEdge<'a>,
    ordinal: EntryOrdinal,
}

impl<'a> ServedEntry<'a> {
    /// The entry at `ordinal` of `graph` and `rank`.
    #[must_use]
    pub fn new(
        graph: Cow<'a, GraphName>,
        rank: PhaseRank,
        edge: ServedEdge<'a>,
        ordinal: EntryOrdinal,
    ) -> Self {
        Self {
            graph,
            rank,
            edge,
            ordinal,
        }
    }

    /// The owned `entry`, served at `ordinal`.
    #[must_use]
    pub fn owned(entry: IndexEntry, ordinal: EntryOrdinal) -> Self {
        let (graph, rank, subject, edge) = entry.into_parts();
        let edge = match edge {
            IndexEdge::Outgoing { predicate, object } => {
                ServedEdge::Outgoing(Row::shared(Triple::new(subject, predicate, object)))
            }
            IndexEdge::AnnotatedBy(descriptor) => {
                ServedEdge::AnnotatedBy(Self::backlink(&descriptor, &subject))
            }
        };
        Self::new(Cow::Owned(graph), rank, edge, ordinal)
    }

    /// The backlink row `descriptor owl:annotatedSource source`.
    #[must_use]
    pub fn backlink(descriptor: &Subject, source: &Subject) -> Row<'static> {
        let source = match source {
            Subject::Iri(value) => Term::Iri(value.clone()),
            Subject::BlankNode(value) => Term::BlankNode(value.clone()),
            Subject::Extension(never) => match *never {},
        };
        Row::shared(Triple::new(
            descriptor.clone(),
            iri(OWL, "annotatedSource"),
            source,
        ))
    }

    /// The graph holding the entry.
    #[must_use]
    pub fn graph(&self) -> &GraphName {
        &self.graph
    }

    /// The phase rank.
    #[must_use]
    pub fn rank(&self) -> PhaseRank {
        self.rank
    }

    /// Where the index holds the entry.
    #[must_use]
    pub fn ordinal(&self) -> EntryOrdinal {
        self.ordinal
    }

    /// The served edge.
    #[must_use]
    pub fn edge(&self) -> &ServedEdge<'a> {
        &self.edge
    }

    /// The RDF row the entry states, backlink or not.
    #[must_use]
    pub fn row(&self) -> &Row<'a> {
        match &self.edge {
            ServedEdge::Outgoing(row) | ServedEdge::AnnotatedBy(row) => row,
        }
    }

    /// Whether the entry is stored in the group of `subject`.
    #[must_use]
    pub fn is_about(&self, subject: &Subject) -> bool {
        match &self.edge {
            ServedEdge::Outgoing(row) => row.subject() == subject,
            ServedEdge::AnnotatedBy(row) => match (row.object(), subject) {
                (Term::Iri(object), Subject::Iri(subject)) => object == subject,
                (Term::BlankNode(object), Subject::BlankNode(subject)) => object == subject,
                _ => false,
            },
        }
    }

    /// The subject of the group storing the entry.
    #[must_use]
    pub fn group_subject(&self) -> Cow<'_, Subject> {
        match &self.edge {
            ServedEdge::Outgoing(row) => Cow::Borrowed(row.subject()),
            ServedEdge::AnnotatedBy(row) => Cow::Owned(match row.object() {
                Term::Iri(value) => Subject::Iri(value.clone()),
                Term::BlankNode(value) => Subject::BlankNode(value.clone()),
                _ => unreachable!("a backlink points at an IRI or a blank node"),
            }),
        }
    }

    /// The owned entry, without its ordinal.
    #[must_use]
    pub fn to_entry(&self) -> IndexEntry {
        let edge = match &self.edge {
            ServedEdge::Outgoing(row) => IndexEdge::Outgoing {
                predicate: row.predicate().clone(),
                object: row.object().clone(),
            },
            ServedEdge::AnnotatedBy(row) => IndexEdge::AnnotatedBy(row.subject().clone()),
        };
        IndexEntry::from_parts(
            self.graph.as_ref().clone(),
            self.rank,
            self.group_subject().into_owned(),
            edge,
        )
    }
}
