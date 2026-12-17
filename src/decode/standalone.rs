//! Blank class expressions and data ranges that no axiom uses.
//!
//! A blank `owl:Class` or `rdfs:Datatype` node (the boolean and enumeration
//! constructors of Mapping Tables 12 and 13) is translated, and its triples
//! consumed, whether or not an axiom uses it: WebOnt I5.26-001 leaves such
//! a class unused and is OWL 2 DL. A restriction (`owl:Restriction`) is
//! consumed only by an axiom that uses it: WebOnt I5.26-010 leaves one
//! unused and is not OWL 2 DL.
use rdf_structural_model::{Subject, Term, Triple};

use super::Decoder;
use crate::encode::{OWL, RDF, RDFS, iri, iri_ref, term, term_ref};
use crate::{DeclarationLookup, Pattern, RdfRead, ReadError};

/// What an unused blank node may be translated as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StandaloneStructure {
    /// A class expression (Mapping §3.2.4).
    ClassExpression,
    /// A data range (Mapping §3.2.3).
    DataRange,
}

impl StandaloneStructure {
    /// Every structure, in the order they are tried.
    pub(crate) const ALL: [Self; 2] = [Self::ClassExpression, Self::DataRange];

    /// The type a node must carry to be translated as this structure.
    fn node_type(self) -> &'static Term {
        match self {
            Self::ClassExpression => term_ref(OWL, "Class"),
            Self::DataRange => term_ref(RDFS, "Datatype"),
        }
    }

    /// The main triple a standalone translation of `node` decodes under:
    /// `node rdf:nil rdf:nil`, which no OWL mapping produces, so none of
    /// the node's own triples is mistaken for a main triple.
    pub(crate) fn main(node: &Subject) -> Triple {
        Triple::new(node.clone(), iri(RDF, "nil"), Term::Iri(iri(RDF, "nil")))
    }
}

impl<R: RdfRead, D: DeclarationLookup<R::Error>> Decoder<'_, R, D> {
    /// Translate `node` as `structure` when it carries the structure's
    /// type, reading its triples; `true` when translated, and the caller
    /// marks them consumed.
    pub(crate) async fn standalone(
        &mut self,
        node: &Subject,
        structure: StandaloneStructure,
    ) -> Result<bool, ReadError<R::Error>> {
        let typed = self
            .contains(Pattern {
                subject: Some(node),
                predicate: Some(iri_ref(RDF, "type")),
                object: Some(structure.node_type()),
            })
            .await?;
        if !typed {
            return Ok(false);
        }
        let value = term(node);
        // bounded: the nodes of one structure, charged to the node budget.
        let mut path = Vec::new();
        match structure {
            StandaloneStructure::ClassExpression => {
                self.expression(value, 0, &mut path).await.map(|_| true)
            }
            StandaloneStructure::DataRange => {
                self.data_range(&value, 0, &mut path).await.map(|_| true)
            }
        }
    }
}
