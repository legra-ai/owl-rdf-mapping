//! One ranked entry of a triple index.
use rdf_structural_model::{GraphName, Quad, Subject, Triple};

use super::{IndexEdge, PhaseRank};

/// An edge stored under its subject at a rank of one graph.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IndexEntry {
    graph: GraphName,
    rank: PhaseRank,
    subject: Subject,
    edge: IndexEdge,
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
        }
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
