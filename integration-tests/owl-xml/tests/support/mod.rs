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

/// Why OWL/XML ingestion into a consumer stopped.
#[derive(Debug)]
pub enum Ingestion<E> {
    /// The OWL/XML reader refused the document.
    Codec(owl_xml_codec::Error),
    /// The consumer refused an event.
    Sink(E),
}

/// Pull every event of `source` and await `consume` on each before pulling
/// the next, so a stalled consumer stalls the reader (back-pressure).
pub async fn read<R, F, E>(
    source: R,
    config: &owl_xml_codec::Config,
    mut consume: F,
) -> Result<(), Ingestion<E>>
where
    R: tokio::io::AsyncRead + Unpin,
    F: AsyncFnMut(owl_xml_codec::OntologyEvent) -> Result<(), E>,
{
    let mut reader = owl_xml_codec::OwlXmlReader::new(source, config.clone());
    while let Some(event) = reader.next_event().await.map_err(Ingestion::Codec)? {
        consume(event).await.map_err(Ingestion::Sink)?;
    }
    Ok(())
}
