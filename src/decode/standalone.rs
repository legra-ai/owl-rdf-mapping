//! Blank class expressions and data ranges that no axiom uses.
//!
//! A blank `owl:Class`, `owl:Restriction` or `rdfs:Datatype` node (Mapping
//! Tables 12 and 13) is translated, and its triples consumed, whether or
//! not an axiom uses it. Mapping §3.2.4: "Each time a pattern is matched,
//! the matched triples are removed from G"; no pattern of Tables 12 and 13
//! requires another triple to refer to its `_:x`. WebOnt I5.26-001 leaves a
//! blank class unused and WebOnt I5.26-010 a blank restriction; both are
//! OWL 2 DL, as the approved test cases label them.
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

    /// The types of which a node must carry one to be translated as this
    /// structure: every pattern of Table 13 types its node `owl:Class` or
    /// `owl:Restriction`, every pattern of Table 12 `rdfs:Datatype`.
    fn node_types(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::ClassExpression => &[(OWL, "Class"), (OWL, "Restriction")],
            Self::DataRange => &[(RDFS, "Datatype")],
        }
    }

    /// The main triple a standalone translation of `node` decodes under:
    /// `node rdf:nil rdf:nil`, which no OWL mapping produces, so none of
    /// the node's own triples is mistaken for a main triple.
    pub(crate) fn main(node: &Subject) -> Triple {
        Triple::new(node.clone(), iri(RDF, "nil"), Term::Iri(iri(RDF, "nil")))
    }
}

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    /// Translate `node` as `structure` when it carries the structure's
    /// type, reading its triples; `true` when translated, and the caller
    /// marks them consumed.
    pub(crate) async fn standalone(
        &mut self,
        node: &Subject,
        structure: StandaloneStructure,
    ) -> Result<bool, ReadError<R::Error, D::Error>> {
        let mut typed = false;
        for (namespace, local) in structure.node_types() {
            typed = self
                .contains(Pattern {
                    subject: Some(node),
                    predicate: Some(iri_ref(RDF, "type")),
                    object: Some(term_ref(namespace, local)),
                })
                .await?;
            if typed {
                break;
            }
        }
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
