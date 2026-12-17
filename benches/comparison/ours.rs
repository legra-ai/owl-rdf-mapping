//! This crate's side: the asynchronous whole-document reverse mapping
//! `DocumentReader` over an indexed graph, and the asynchronous forward
//! mapping `OntologyHeader::emit` and `emit_axiom`.

use std::convert::Infallible;

use iri_rfc3987::Iri;
use owl_rdf_mapping::{
    CancellationToken, DocumentDeclarations, DocumentItem, DocumentReader, HeaderItem, HeaderItems,
    Limits, OntologyHeader, TripleSink, emit_axiom,
};
use owl_structural_model::{Axiom, OntologyId};
use rdf_structural_model::Triple;
use tokio::runtime::Runtime;

use crate::{convert, corpus::ONTOLOGY, graph::Graph};

/// Every axiom of the document graph built from `triples`; the header
/// items are read and dropped. Any refused root fails the benchmark.
pub fn read(runtime: &Runtime, triples: Vec<Triple>) -> Vec<Axiom> {
    runtime.block_on(async {
        let graph = Graph::index(triples);
        let limits = Limits::default();
        let cancellation = CancellationToken::default();
        let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
        let mut axioms = Vec::new();
        while let Some(entry) = reader.next().await.unwrap() {
            let (root, outcome) = entry.into_parts();
            match outcome.unwrap_or_else(|error| panic!("{root:?}: {error}")) {
                DocumentItem::Axiom(axiom) => axioms.push(*axiom),
                DocumentItem::Ontology(_) | DocumentItem::Header(_) => {}
            }
        }
        axioms
    })
}

/// Parse RDF/XML with oxrdfio, the parser horned-owl uses, then `read`.
pub fn read_rdfxml(runtime: &Runtime, rdfxml: &[u8]) -> Vec<Axiom> {
    let scope = convert::document_scope();
    let triples = oxrdfio::RdfParser::from_format(oxrdfio::RdfFormat::RdfXml)
        .for_slice(rdfxml)
        .map(|quad| convert::triple(&oxrdf::Triple::from(quad.unwrap()), &scope))
        .collect();
    read(runtime, triples)
}

/// A sink that counts the triples it is given.
#[derive(Default)]
struct Counter(usize);

impl TripleSink for Counter {
    type Error = Infallible;

    async fn emit(&mut self, _: Triple) -> Result<(), Self::Error> {
        self.0 += 1;
        Ok(())
    }
}

/// The corpus header has no imports or annotations.
struct NoItems;

impl HeaderItems for NoItems {
    type Error = Infallible;

    async fn next(&mut self) -> Result<Option<HeaderItem>, Self::Error> {
        Ok(None)
    }
}

/// The triples of the ontology header and of every axiom.
pub fn write(runtime: &Runtime, axioms: &[Axiom]) -> usize {
    runtime.block_on(async {
        let ontology = Iri::parse_owned(ONTOLOGY.to_owned()).unwrap();
        let limits = Limits::default();
        let cancellation = CancellationToken::default();
        let mut sink = Counter::default();
        let scope = Iri::parse_owned("urn:bench:header".to_owned()).unwrap();
        OntologyHeader::try_new(&OntologyId::named(ontology), None)
            .unwrap()
            .emit(&mut NoItems, scope, &limits, &cancellation, &mut sink)
            .await
            .unwrap();
        for (index, axiom) in axioms.iter().enumerate() {
            let scope = Iri::parse_owned(format!("urn:bench:axiom:{index}")).unwrap();
            emit_axiom(axiom, scope, &limits, &cancellation, &mut sink)
                .await
                .unwrap();
        }
        sink.0
    })
}
