//! The phase in which a triple is visited by a whole-graph reverse mapping.
use rdf_structural_model::{Subject, Term, Triple};
use serde::{Deserialize, Serialize};

use crate::encode::{OWL, RDF, iri};

/// Sort phase of an index entry: ontology headers, then named typing, then
/// everything else.
///
/// The `rdf:type owl:Ontology` triples come first so a reader can find the
/// ontology subjects and emit their headers before any axiom.
/// Every `rdf:type` triple of a named subject is a typing triple. Visiting
/// them first lets a decoder learn the vocabulary of a graph, bounded by its
/// number of named entities, before any axiom that uses it, whatever the
/// order in which the triples arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PhaseRank {
    /// `rdf:type owl:Ontology` triples.
    Header,
    /// Other `rdf:type` triples whose subject is an IRI.
    Typing,
    /// All other triples and every reification backlink.
    Body,
}

impl PhaseRank {
    /// Every rank, in visiting order.
    pub const ALL: [Self; 3] = [Self::Header, Self::Typing, Self::Body];

    /// The rank of one RDF triple.
    #[must_use]
    pub fn of(triple: &Triple) -> Self {
        if triple.predicate() == &iri(RDF, "type")
            && triple.object() == &Term::Iri(iri(OWL, "Ontology"))
        {
            Self::Header
        } else if matches!(triple.subject(), Subject::Iri(_))
            && triple.predicate() == &iri(RDF, "type")
        {
            Self::Typing
        } else {
            Self::Body
        }
    }

    /// Whether a subject can carry entries of this rank.
    #[must_use]
    pub fn admits(self, subject: &Subject) -> bool {
        match self {
            Self::Typing => matches!(subject, Subject::Iri(_)),
            Self::Header | Self::Body => true,
        }
    }
}
