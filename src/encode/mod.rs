//! Bounded forward translation of one supported axiom, streamed into a sink.
mod axiom;
mod encoder;
mod expression;
mod header;
mod vocabulary;

pub use axiom::emit_axiom;
pub use header::{HeaderError, HeaderItem, HeaderItems, HeaderMapError, OntologyHeader};
pub(crate) use vocabulary::{
    OWL, RDF, RDFS, XSD_BOOLEAN, iri, is_owl_thing, is_rdfs_literal, structural_predicate, subject,
    term,
};
