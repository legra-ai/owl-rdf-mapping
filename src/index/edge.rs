//! One edge stored under a subject in a triple index.
use crate::encode::name;
use iri_rfc3987::Iri;
use rdf_structural_model::{Subject, Term, Triple};
use serde::{Deserialize, Serialize};

use crate::encode::{OWL, RDF, iri};

/// Sort class of an edge within one subject group.
///
/// `rdf:type` edges come first so a streaming consumer knows what a
/// structural node is before it sees the node's other edges; header edges
/// follow, so imports precede ontology annotations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EdgeClass {
    /// An `rdf:type` edge.
    Typing,
    /// An `owl:versionIRI` or `owl:imports` edge, which an ontology header
    /// states before its annotations.
    Header,
    /// Any other outgoing edge.
    Outgoing,
    /// A reification descriptor naming this subject as `owl:annotatedSource`.
    AnnotatedBy,
}

impl EdgeClass {
    /// Every class, in group order.
    pub const ALL: [Self; 4] = [
        Self::Typing,
        Self::Header,
        Self::Outgoing,
        Self::AnnotatedBy,
    ];

    /// The class as one stored byte.
    #[must_use]
    pub fn to_byte(self) -> u8 {
        self as u8
    }

    /// The class of a stored byte.
    #[must_use]
    pub fn from_byte(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|class| class.to_byte() == byte)
    }

    /// The class of an outgoing edge with `predicate`.
    #[must_use]
    pub fn of_predicate(predicate: &Iri<String>) -> Self {
        if predicate == name(RDF, "type") {
            Self::Typing
        } else if predicate == name(OWL, "versionIRI") || predicate == name(OWL, "imports") {
            Self::Header
        } else {
            Self::Outgoing
        }
    }
}

/// An edge of a subject group.
///
/// Besides the subject's own outgoing edges, a group carries the inverse of
/// every `owl:annotatedSource` edge that points at it, so the reification
/// descriptors of an axiom are found by a subject seek alone.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IndexEdge {
    /// An outgoing edge `subject predicate object`.
    Outgoing {
        /// The edge predicate.
        predicate: Iri<String>,
        /// The edge object.
        object: Term,
    },
    /// The descriptor `descriptor owl:annotatedSource subject` exists.
    AnnotatedBy(Subject),
}

impl IndexEdge {
    /// Its sort class within the group.
    #[must_use]
    pub fn class(&self) -> EdgeClass {
        match self {
            Self::Outgoing { predicate, .. } => EdgeClass::of_predicate(predicate),
            Self::AnnotatedBy(_) => EdgeClass::AnnotatedBy,
        }
    }

    /// The backlink an `owl:annotatedSource` triple adds under its object.
    #[must_use]
    pub fn backlink(triple: &Triple) -> Option<(Subject, Self)> {
        if triple.predicate() != name(OWL, "annotatedSource") {
            return None;
        }
        let source = match triple.object() {
            Term::Iri(value) => Subject::Iri(value.clone()),
            Term::BlankNode(value) => Subject::BlankNode(value.clone()),
            _ => return None,
        };
        Some((source, Self::AnnotatedBy(triple.subject().clone())))
    }

    /// The RDF triple this edge states about `subject`.
    #[must_use]
    pub fn triple(&self, subject: &Subject) -> Triple {
        match self {
            Self::Outgoing { predicate, object } => {
                Triple::new(subject.clone(), predicate.clone(), object.clone())
            }
            Self::AnnotatedBy(descriptor) => {
                let source = match subject {
                    Subject::Iri(value) => Term::Iri(value.clone()),
                    Subject::BlankNode(value) => Term::BlankNode(value.clone()),
                    Subject::Extension(never) => match *never {},
                };
                Triple::new(descriptor.clone(), iri(OWL, "annotatedSource"), source)
            }
        }
    }
}
