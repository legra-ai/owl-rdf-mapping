//! This crate's side: the asynchronous reverse mapping `read_axiom` over an
//! indexed graph, and the asynchronous forward mapping `emit_axiom`.

use std::convert::Infallible;

use iri_rfc3987::Iri;
use owl_rdf_mapping::{
    CancellationToken, Limits, TripleSink, emit_axiom, map_ontology_header, read_axiom,
};
use owl_structural_model::{Axiom, OntologyId};
use rdf_structural_model::Triple;
use tokio::runtime::Runtime;

use crate::{convert, corpus::ONTOLOGY, graph::Graph};

/// Every axiom of the graph built from `triples`, read through `read_axiom`.
pub fn read(runtime: &Runtime, triples: Vec<Triple>) -> Vec<Axiom> {
    runtime.block_on(async {
        let graph = Graph::index(triples);
        let limits = Limits::default();
        let cancellation = CancellationToken::default();
        let mut axioms = Vec::new();
        for root in graph.roots() {
            axioms.push(
                read_axiom(root, &graph, &limits, &cancellation)
                    .await
                    .unwrap(),
            );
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

/// The triples of the ontology header and of every axiom.
pub fn write(runtime: &Runtime, axioms: &[Axiom]) -> usize {
    runtime.block_on(async {
        let ontology = Iri::parse_owned(ONTOLOGY.to_owned()).unwrap();
        let header = map_ontology_header(&OntologyId::named(ontology), None, [])
            .unwrap()
            .count();
        let limits = Limits::default();
        let cancellation = CancellationToken::default();
        let mut sink = Counter::default();
        for (index, axiom) in axioms.iter().enumerate() {
            let scope = Iri::parse_owned(format!("urn:bench:axiom:{index}")).unwrap();
            emit_axiom(axiom, scope, &limits, &cancellation, &mut sink)
                .await
                .unwrap();
        }
        header + sink.0
    })
}
