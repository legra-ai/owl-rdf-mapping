//! The indexed full scan yields the ontology header before any axiom, as a
//! streaming document writer requires, whatever the subject order.
mod support;

use owl_rdf_mapping::index::{
    GraphDocumentReader, GraphScope, IndexedGraph, MemoryQuadIndexWriter, QuadIndexWriter,
};
use owl_rdf_mapping::{CancellationToken, DocumentDeclarations, DocumentItem, HeaderItem, Limits};
use rdf_structural_model::{GraphName, Literal, Quad, Subject, Term, Triple};
use support::{OWL, RDF, RDFS, iri, vocab};

fn named(value: &str) -> Subject {
    Subject::Iri(iri(value))
}

#[tokio::test]
async fn header_items_precede_every_axiom() {
    // The ontology IRI sorts after the classes' IRIs, and the annotation
    // predicate before `owl:imports`, in byte order.
    let ontology = named("urn:z:ontology");
    let triples = vec![
        Triple::new(
            named("urn:a:A"),
            vocab(RDF, "type"),
            Term::Iri(vocab(OWL, "Class")),
        ),
        Triple::new(
            named("urn:a:B"),
            vocab(RDF, "type"),
            Term::Iri(vocab(OWL, "Class")),
        ),
        Triple::new(
            named("urn:a:A"),
            vocab(RDFS, "subClassOf"),
            Term::Iri(iri("urn:a:B")),
        ),
        Triple::new(
            ontology.clone(),
            vocab(OWL, "imports"),
            Term::Iri(iri("urn:other")),
        ),
        Triple::new(
            ontology.clone(),
            iri("http://purl.org/dc/terms/title"),
            Term::Literal(Literal::string("Example")),
        ),
        Triple::new(
            named("http://purl.org/dc/terms/title"),
            vocab(RDF, "type"),
            Term::Iri(vocab(OWL, "AnnotationProperty")),
        ),
        Triple::new(
            ontology,
            vocab(RDF, "type"),
            Term::Iri(vocab(OWL, "Ontology")),
        ),
    ];
    let mut writer = MemoryQuadIndexWriter::new(GraphScope::PerGraph);
    for triple in triples {
        writer
            .insert(Quad::new(triple, GraphName::Default))
            .await
            .unwrap();
    }
    let index = writer.seal().await.unwrap();
    let graph = IndexedGraph::new(&index, GraphName::Default);
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let mut reader =
        GraphDocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
    let mut kinds = Vec::new();
    while let Some(entry) = reader.next().await.unwrap() {
        kinds.push(match entry.entry().outcome().unwrap() {
            DocumentItem::Ontology(_) => "ontology",
            DocumentItem::Header(HeaderItem::Import(_)) => "import",
            DocumentItem::Header(_) => "annotation",
            DocumentItem::Axiom(_) => "axiom",
        });
    }
    assert_eq!(
        kinds,
        [
            "ontology",
            "import",
            "annotation",
            "axiom",
            "axiom",
            "axiom",
            "axiom"
        ]
    );
}

/// Mapping §3.1.2 Table 4: the prior version that the header names through
/// `owl:priorVersion` sorts first and is itself typed `owl:Ontology` (the
/// WebOnt wine ontology); it is not a second header.
#[tokio::test]
async fn an_ontology_named_by_the_header_is_not_a_header() {
    let (header, prior) = (named("urn:z:wine"), named("urn:a:wine-prior"));
    let ontology = Term::Iri(vocab(OWL, "Ontology"));
    let triples = [
        Triple::new(prior.clone(), vocab(RDF, "type"), ontology.clone()),
        Triple::new(header.clone(), vocab(RDF, "type"), ontology),
        Triple::new(
            header,
            vocab(OWL, "priorVersion"),
            Term::Iri(iri("urn:a:wine-prior")),
        ),
        Triple::new(
            named("urn:a:A"),
            vocab(RDF, "type"),
            Term::Iri(vocab(OWL, "Class")),
        ),
    ];
    let mut writer = MemoryQuadIndexWriter::new(GraphScope::PerGraph);
    for triple in triples {
        writer
            .insert(Quad::new(triple, GraphName::Default))
            .await
            .unwrap();
    }
    let index = writer.seal().await.unwrap();
    let graph = IndexedGraph::new(&index, GraphName::Default);
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let mut reader =
        GraphDocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
    let mut kinds = Vec::new();
    while let Some(entry) = reader.next().await.unwrap() {
        kinds.push(match entry.entry().outcome() {
            Ok(DocumentItem::Ontology(_)) => "ontology",
            Ok(DocumentItem::Header(_)) => "annotation",
            Ok(DocumentItem::Axiom(_)) => "axiom",
            Err(error) => panic!("{error}"),
        });
    }
    assert_eq!(kinds, ["ontology", "annotation", "axiom"]);
}
