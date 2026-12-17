//! One ranked entry of a triple index.
use rdf_structural_model::{GraphName, Quad, Subject, Triple};

use super::{EntryOrdinal, IndexEdge, PhaseRank};

/// An edge stored under its subject at a rank of one graph.
///
/// An entry served by an index carries its [`EntryOrdinal`]; equality and
/// hashing ignore it, so an entry equals the one [`Self::of`] builds.
#[derive(Debug, Clone)]
pub struct IndexEntry {
    graph: GraphName,
    rank: PhaseRank,
    subject: Subject,
    edge: IndexEdge,
    ordinal: Option<EntryOrdinal>,
}

impl PartialEq for IndexEntry {
    fn eq(&self, other: &Self) -> bool {
        (&self.graph, self.rank, &self.subject, &self.edge)
            == (&other.graph, other.rank, &other.subject, &other.edge)
    }
}

impl Eq for IndexEntry {}

impl std::hash::Hash for IndexEntry {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (&self.graph, self.rank, &self.subject, &self.edge).hash(state);
    }
}

impl IndexEntry {
    pub(super) fn from_parts(
        graph: GraphName,
        rank: PhaseRank,
        subject: Subject,
        edge: IndexEdge,
    ) -> Self {
        Self {
            graph,
            rank,
            subject,
            edge,
            ordinal: None,
        }
    }

    /// This entry as served at `ordinal` of an index.
    #[must_use]
    pub fn at(mut self, ordinal: EntryOrdinal) -> Self {
        self.ordinal = Some(ordinal);
        self
    }

    /// Where the index that served this entry holds it; `None` for an
    /// entry built from a quad.
    #[must_use]
    pub fn ordinal(&self) -> Option<EntryOrdinal> {
        self.ordinal
    }

    /// The entries one quad contributes: its own edge, plus a backlink under
    /// the annotated source of an `owl:annotatedSource` triple in the same
    /// graph.
    #[must_use]
    pub fn of(quad: Quad) -> (Self, Option<Self>) {
        let (triple, graph) = quad.into_parts();
        let backlink = IndexEdge::backlink(&triple)
            .map(|(source, edge)| Self::from_parts(graph.clone(), PhaseRank::Body, source, edge));
        let rank = PhaseRank::of(&triple);
        let (subject, predicate, object) = triple.into_parts();
        let own = Self::from_parts(
            graph,
            rank,
            subject,
            IndexEdge::Outgoing { predicate, object },
        );
        (own, backlink)
    }

    /// The entry's graph, rank, subject and edge.
    pub(super) fn into_parts(self) -> (GraphName, PhaseRank, Subject, IndexEdge) {
        (self.graph, self.rank, self.subject, self.edge)
    }

    /// The graph holding the entry.
    #[must_use]
    pub fn graph(&self) -> &GraphName {
        &self.graph
    }

    /// The entry rank.
    #[must_use]
    pub fn rank(&self) -> PhaseRank {
        self.rank
    }

    /// The group subject.
    #[must_use]
    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    /// The stored edge.
    #[must_use]
    pub fn edge(&self) -> &IndexEdge {
        &self.edge
    }

    /// The RDF triple this entry states.
    #[must_use]
    pub fn triple(&self) -> Triple {
        self.edge.triple(&self.subject)
    }

    /// The original graph triple, or `None` for a reification backlink.
    #[must_use]
    pub fn into_graph_triple(self) -> Option<Triple> {
        match self.edge {
            IndexEdge::Outgoing { predicate, object } => {
                Some(Triple::new(self.subject, predicate, object))
            }
            IndexEdge::AnnotatedBy(_) => None,
        }
    }
}
