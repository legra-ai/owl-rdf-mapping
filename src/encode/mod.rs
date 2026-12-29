//! Bounded forward translation of one supported axiom, streamed into a sink.
mod axiom;
mod encoder;
mod expression;
mod header;
mod open;
mod relation;
mod terms;
mod vocabulary;

pub use axiom::emit_axiom;
pub use header::{HeaderError, HeaderItem, HeaderItems, HeaderMapError, OntologyHeader};
pub(crate) use terms::{Name, OWL, RDF, RDFS, XSD_BOOLEAN, iri, iri_ref, name, term_ref};
pub(crate) use vocabulary::{
    axiom_predicate, is_owl_thing, is_rdfs_literal, structural_predicate, subject, term,
};
