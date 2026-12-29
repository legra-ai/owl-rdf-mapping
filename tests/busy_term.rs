//! A term with very many annotated axioms: finding the annotations of one
//! axiom must not cost what the other axioms of the term have.
mod support;

use owl_rdf_mapping::{
    CancellationToken, DocumentDeclarations, DocumentItem, Limits, MappingError, ReadError,
    index::{GraphDocumentReader, GraphScope, IndexedGraph, MemoryQuadIndexWriter},
    read_axiom,
};
use owl_structural_model::{Annotation, Axiom, MemoryBudget};
use rdf_structural_model::{BlankNodeId, GraphName, Literal, Quad, Subject, Term, Triple};
use support::{Graph, OWL, RDF, RDFS, iri, run, triple, vocab};

const AXIOMS: usize = 1_000;

fn busy() -> Subject {
    Subject::Iri(iri("urn:busy"))
}

fn text(value: &str) -> Term {
    Term::Literal(Literal::string(value))
}

/// `busy rdfs:label "label <index>"`.
fn label(index: usize) -> Triple {
    triple(busy(), RDFS, "label", text(&format!("label {index}")))
}

/// The `owl:Axiom` node that gives `label(index)` one comment per `comments`.
fn descriptor(index: usize, comments: &[String]) -> Vec<Triple> {
    let node = BlankNodeId::try_new(iri("urn:document"), format!("d{index}")).unwrap();
    let node = Subject::BlankNode(node);
    let own = |ns: &str, name: &str, object: Term| triple(node.clone(), ns, name, object);
    let mut rows = vec![
        own(RDF, "type", Term::Iri(vocab(OWL, "Axiom"))),
        own(OWL, "annotatedSource", Term::Iri(iri("urn:busy"))),
        own(OWL, "annotatedProperty", Term::Iri(vocab(RDFS, "label"))),
        own(OWL, "annotatedTarget", label(index).object().clone()),
    ];
    rows.extend(comments.iter().map(|it| own(RDFS, "comment", text(it))));
    rows
}

fn comment(index: usize) -> String {
    format!("comment {index}")
}

/// `AXIOMS` labels of one term, each with one comment of its own.
fn document() -> Vec<Triple> {
    (0..AXIOMS)
        .flat_map(|index| {
            let mut rows = vec![label(index)];
            rows.extend(descriptor(index, &[comment(index)]));
            rows
        })
        .collect()
}

fn comments(axiom: &Axiom) -> Vec<Term> {
    let value = |it: &Annotation| match it.value() {
        owl_structural_model::AnnotationValue::Literal(value) => Term::Literal(value.clone()),
        other => panic!("not a comment: {other:?}"),
    };
    axiom.annotations().as_slice().iter().map(value).collect()
}

/// Reads `rows` as a document from the index in memory: each label's number
/// with its axiom, or why it was refused.
fn labels(rows: Vec<Triple>) -> Vec<(usize, Result<Axiom, MappingError>)> {
    let mut writer = MemoryQuadIndexWriter::new(GraphScope::PerGraph);
    let ontology = Subject::Iri(iri("urn:o"));
    let ontology = triple(ontology, RDF, "type", Term::Iri(vocab(OWL, "Ontology")));
    for row in rows.into_iter().chain([ontology]) {
        writer.push(Quad::new(row, GraphName::Default)).unwrap();
    }
    let index = writer.finish().unwrap();
    let graph = IndexedGraph::new(&index, GraphName::Default);
    let (limits, token) = (Limits::default(), CancellationToken::default());
    let mut reader = GraphDocumentReader::new(&graph, &DocumentDeclarations, &limits, &token);
    let mut found = Vec::new();
    while let Some(entry) = run(reader.next()).unwrap() {
        let (root, outcome) = entry.into_parts().1.into_parts();
        if root.subject() != &busy() {
            continue;
        }
        let Term::Literal(value) = root.object() else {
            panic!("not a label: {root:?}");
        };
        let number = value.lexical().strip_prefix("label ").unwrap();
        let axiom = outcome.map(|item| match item {
            DocumentItem::Axiom(axiom) => *axiom,
            other => panic!("not an axiom: {other:?}"),
        });
        found.push((number.parse().unwrap(), axiom));
    }
    found
}

#[test]
fn every_axiom_of_a_busy_term_has_its_own_annotation() {
    let found = labels(document());
    assert_eq!(found.len(), AXIOMS);
    for (number, axiom) in found {
        assert_eq!(comments(&axiom.unwrap()), [text(&comment(number))]);
    }
}

#[test]
fn a_malformed_annotation_is_noticed_for_every_axiom_of_the_term() {
    for missing in ["annotatedProperty", "annotatedTarget"] {
        let mut rows: Vec<_> = (0..3).map(label).collect();
        rows.extend(descriptor(0, &[comment(0)]));
        rows.retain(|row| row.predicate() != &vocab(OWL, missing));
        let found = labels(rows);
        assert_eq!(found.len(), 3);
        for (number, axiom) in found {
            let malformed = matches!(axiom, Err(MappingError::Malformed(_)));
            assert!(malformed, "{missing}, label {number}: {axiom:?}");
        }
    }
}

#[test]
fn annotations_of_other_axioms_do_not_count_in_a_store_that_only_has_lookups() {
    let axiom = run(read_axiom(
        &label(AXIOMS - 1),
        &Graph::new(document()),
        &DocumentDeclarations,
        &Limits::default(),
        &CancellationToken::default(),
    ))
    .unwrap();
    assert_eq!(comments(&axiom), [text(&comment(AXIOMS - 1))]);
}

#[test]
fn the_annotations_of_the_axiom_itself_count() {
    let own: Vec<String> = (0..5_000).map(comment).collect();
    let mut rows = vec![label(0)];
    rows.extend(descriptor(0, &own));
    let read = run(read_axiom(
        &label(0),
        &Graph::new(rows),
        &DocumentDeclarations,
        &Limits::within(MemoryBudget::mebibytes(1)),
        &CancellationToken::default(),
    ));
    assert!(
        matches!(read, Err(ReadError::Mapping(MappingError::Limit(_)))),
        "{read:?}"
    );
}

#[test]
fn passing_over_the_annotations_of_other_axioms_can_be_cancelled() {
    let token = CancellationToken::default();
    let mut graph = Graph::new(document());
    graph.cancellation = Some((&token, 500));
    let read = run(read_axiom(
        &label(AXIOMS - 1),
        &graph,
        &DocumentDeclarations,
        &Limits::default(),
        &token,
    ));
    assert!(
        matches!(read, Err(ReadError::Mapping(MappingError::Cancelled))),
        "{read:?}"
    );
    assert!(graph.polls.get() <= 501, "{}", graph.polls.get());
}
