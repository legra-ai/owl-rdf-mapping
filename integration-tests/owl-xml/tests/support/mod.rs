//! Test-only collection of a streamed axiom mapping.
#![allow(dead_code)]
use std::convert::Infallible;

use iri_rfc3987::Iri;
use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, TripleSink, emit_axiom};
use owl_structural_model::Axiom;
use rdf_structural_model::Triple;

/// A mapped axiom collected from the streaming sink for assertions.
pub struct MappedAxiom {
    pub root: Triple,
    // bounded: one test axiom maps to fewer than 100 triples.
    pub triples: Vec<Triple>,
}

#[derive(Default)]
struct CollectingSink(Vec<Triple>);
impl TripleSink for CollectingSink {
    type Error = Infallible;
    async fn emit(&mut self, triple: Triple) -> Result<(), Self::Error> {
        self.0.push(triple);
        Ok(())
    }
}

/// Stream one axiom through `emit_axiom` into an in-memory test sink.
pub async fn map_axiom(
    axiom: &Axiom,
    scope: Iri<String>,
    limits: &Limits,
    cancellation: &CancellationToken,
) -> Result<MappedAxiom, MappingError> {
    let mut sink = CollectingSink::default();
    match emit_axiom(axiom, scope, limits, cancellation, &mut sink).await {
        Ok(root) => Ok(MappedAxiom {
            root,
            triples: sink.0,
        }),
        Err(ReadError::Mapping(error)) => Err(error),
        Err(ReadError::Access(never)) => match never {},
    }
}
