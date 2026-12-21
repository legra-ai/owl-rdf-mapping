//! Whole-document reverse mapping (Mapping §3): header, root selection, axioms.
mod support;

use std::convert::Infallible;

use owl_rdf_mapping::{
    CancellationToken, DocumentDeclarations, DocumentItem, DocumentReader, HeaderItem, Limits,
    MappingError, OntologyNode, ReadError, WithoutLeftoverDetection,
};
use owl_structural_model::{
    Annotation, AnnotationSubject, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression,
    Entity, Individual, ObjectPropertyExpression, OntologyId,
};
use rdf_structural_model::{BlankNodeId, Literal, Subject, Term, Triple};
use support::*;

fn blank(label: &str) -> BlankNodeId {
    BlankNodeId::try_new(iri("urn:document"), label.to_owned()).unwrap()
}
fn node(label: &str) -> Subject {
    Subject::BlankNode(blank(label))
}
fn object(label: &str) -> Term {
    Term::BlankNode(blank(label))
}
fn text(value: &str) -> Term {
    Term::Literal(Literal::string(value))
}

type Outcome = Result<DocumentItem, MappingError>;

/// Pull every entry; the reader itself never collects the document.
fn read_all(rows: Vec<Triple>) -> Result<Vec<(Triple, Outcome)>, ReadError<Infallible>> {
    let graph = Graph::new(rows);
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    let graph = WithoutLeftoverDetection::new(graph);
    let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
    // bounded: test fixtures hold fewer than 100 triples.
    let mut entries = Vec::new();
    while let Some(entry) = run(reader.next())? {
        let (root, outcome) = entry.into_parts();
        entries.push((root.to_triple(), outcome));
    }
    Ok(entries)
}

fn items(rows: Vec<Triple>) -> Vec<DocumentItem> {
    read_all(rows)
        .unwrap()
        .into_iter()
        .map(|(root, outcome)| outcome.unwrap_or_else(|e| panic!("{root:?}: {e}")))
        .collect()
}

fn ontology() -> Subject {
    Subject::Iri(iri("urn:ontology"))
}

/// Mapping §3.1.2: the ontology header yields the ontology ID (with its
/// version IRI), each import and each ontology annotation, including
/// `owl:Annotation`-reified nested annotations.
#[test]
fn header_yields_identity_imports_and_nested_annotations() {
    let rows = vec![
        triple(ontology(), RDF, "type", Term::Iri(vocab(OWL, "Ontology"))),
        triple(
            ontology(),
            OWL,
            "versionIRI",
            Term::Iri(iri("urn:ontology:1")),
        ),
        triple(ontology(), OWL, "imports", Term::Iri(iri("urn:imported"))),
        triple(ontology(), RDFS, "label", text("Example")),
        triple(node("a"), RDF, "type", Term::Iri(vocab(OWL, "Annotation"))),
        triple(
            node("a"),
            OWL,
            "annotatedSource",
            Term::Iri(iri("urn:ontology")),
        ),
        triple(
            node("a"),
            OWL,
            "annotatedProperty",
            Term::Iri(vocab(RDFS, "label")),
        ),
        triple(node("a"), OWL, "annotatedTarget", text("Example")),
        triple(node("a"), RDFS, "comment", text("nested")),
    ];
    assert_eq!(
        items(rows),
        vec![
            DocumentItem::Ontology(OntologyId::versioned(
                iri("urn:ontology"),
                iri("urn:ontology:1")
            )),
            DocumentItem::Header(HeaderItem::Import(iri("urn:imported"))),
            DocumentItem::Header(HeaderItem::Annotation(
                Annotation::new(
                    vocab(RDFS, "label"),
                    AnnotationValue::Literal(Literal::string("Example"))
                )
                .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
                    vocab(RDFS, "comment"),
                    AnnotationValue::Literal(Literal::string("nested")),
                )]))
            )),
        ]
    );
}

#[test]
fn anonymous_ontology_header() {
    let rows = vec![triple(
        node("o"),
        RDF,
        "type",
        Term::Iri(vocab(OWL, "Ontology")),
    )];
    assert_eq!(
        items(rows),
        vec![DocumentItem::Ontology(OntologyId::anonymous())]
    );
}

/// Mapping §3.1.2: "It MUST be possible to match exactly one such pattern
/// [Table 4] to G in exactly one way." A graph with two ontology headers
/// is not an ontology document. Neither header is preferred, since which
/// comes first is the store's choice: both are read, then the reader ends
/// with a typed refusal naming them in `OntologyNode` order.
#[test]
fn a_second_ontology_header_refuses_the_document() {
    let rows = vec![
        triple(ontology(), RDF, "type", Term::Iri(vocab(OWL, "Ontology"))),
        triple(
            Subject::Iri(iri("urn:other")),
            RDF,
            "type",
            Term::Iri(vocab(OWL, "Ontology")),
        ),
    ];
    let node = |subject: Subject| Box::new(OntologyNode::new(subject));
    let (mut least, mut next) = (node(ontology()), node(Subject::Iri(iri("urn:other"))));
    if next < least {
        std::mem::swap(&mut least, &mut next);
    }
    let graph = WithoutLeftoverDetection::new(Graph::new(rows));
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
    for _ in 0..2 {
        let entry = run(reader.next()).unwrap().expect("a header");
        assert!(matches!(entry.outcome(), Ok(DocumentItem::Ontology(_))));
    }
    match run(reader.next()) {
        Err(ReadError::Mapping(refusal)) => assert_eq!(
            refusal,
            MappingError::MultipleOntologyHeaders {
                first: least,
                second: next,
            }
        ),
        other => panic!("expected a refused document: {other:?}"),
    }
    assert!(matches!(run(reader.next()), Ok(None)));
    assert!(reader.coverage().is_none());
}

/// Mapping §3: only axiom main triples start an axiom; structural,
/// list, restriction and reification triples are consumed by their root.
#[test]
fn every_axiom_is_found_from_its_main_triple_and_structure_is_consumed() {
    let rows = vec![
        triple(ontology(), RDF, "type", Term::Iri(vocab(OWL, "Ontology"))),
        declaration("urn:A", "Class"),
        declaration("urn:B", "Class"),
        declaration("urn:p", "ObjectProperty"),
        // A ⊑ ∃p.B, annotated
        triple(Subject::Iri(iri("urn:A")), RDFS, "subClassOf", object("r")),
        triple(node("r"), RDF, "type", Term::Iri(vocab(OWL, "Restriction"))),
        triple(node("r"), OWL, "onProperty", Term::Iri(iri("urn:p"))),
        triple(node("r"), OWL, "someValuesFrom", Term::Iri(iri("urn:B"))),
        triple(node("x"), RDF, "type", Term::Iri(vocab(OWL, "Axiom"))),
        triple(node("x"), OWL, "annotatedSource", Term::Iri(iri("urn:A"))),
        triple(
            node("x"),
            OWL,
            "annotatedProperty",
            Term::Iri(vocab(RDFS, "subClassOf")),
        ),
        triple(node("x"), OWL, "annotatedTarget", object("r")),
        triple(node("x"), RDFS, "comment", text("why")),
        // GCI: ∃p.A ⊑ B
        triple(node("g"), RDF, "type", Term::Iri(vocab(OWL, "Restriction"))),
        triple(node("g"), OWL, "onProperty", Term::Iri(iri("urn:p"))),
        triple(node("g"), OWL, "someValuesFrom", Term::Iri(iri("urn:A"))),
        triple(node("g"), RDFS, "subClassOf", Term::Iri(iri("urn:B"))),
        // DisjointClasses(A B)
        triple(
            node("d"),
            RDF,
            "type",
            Term::Iri(vocab(OWL, "AllDisjointClasses")),
        ),
        triple(node("d"), OWL, "members", object("l1")),
        triple(node("l1"), RDF, "first", Term::Iri(iri("urn:A"))),
        triple(node("l1"), RDF, "rest", object("l2")),
        triple(node("l2"), RDF, "first", Term::Iri(iri("urn:B"))),
        triple(node("l2"), RDF, "rest", Term::Iri(vocab(RDF, "nil"))),
        // anonymous individual assertions
        triple(node("i"), RDF, "type", Term::Iri(iri("urn:A"))),
        triple(node("i"), RDFS, "label", text("someone")),
    ];
    let some = |filler: &str| {
        ClassExpression::object_some_values_from(
            ObjectPropertyExpression::named(iri("urn:p")),
            ClassExpression::named(iri(filler)),
        )
    };
    let axiom = |axiom: Axiom| DocumentItem::Axiom(Box::new(axiom));
    assert_eq!(
        items(rows)[1..],
        [
            axiom(Axiom::declaration(Entity::class(iri("urn:A")))),
            axiom(Axiom::declaration(Entity::class(iri("urn:B")))),
            axiom(Axiom::declaration(Entity::object_property(iri("urn:p")))),
            axiom(
                Axiom::sub_class_of(ClassExpression::named(iri("urn:A")), some("urn:B"))
                    .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
                        vocab(RDFS, "comment"),
                        AnnotationValue::Literal(Literal::string("why")),
                    )]))
            ),
            axiom(Axiom::sub_class_of(
                some("urn:A"),
                ClassExpression::named(iri("urn:B"))
            )),
            axiom(
                Axiom::disjoint_classes(vec![
                    ClassExpression::named(iri("urn:A")),
                    ClassExpression::named(iri("urn:B")),
                ])
                .unwrap()
            ),
            axiom(Axiom::class_assertion(
                ClassExpression::named(iri("urn:A")),
                Individual::Anonymous(blank("i")),
            )),
            axiom(Axiom::AnnotationAssertion {
                property: vocab(RDFS, "label"),
                subject: AnnotationSubject::AnonymousIndividual(blank("i")),
                value: AnnotationValue::Literal(Literal::string("someone")),
                annotations: Default::default(),
            }),
        ]
    );
}

/// A refused root is reported with its typed error and the stream goes on.
#[test]
fn a_refused_root_does_not_end_the_document() {
    let rows = vec![
        triple(ontology(), RDF, "type", Term::Iri(vocab(OWL, "Ontology"))),
        triple(
            Subject::Iri(iri("urn:x")),
            "urn:",
            "undeclared",
            text("value"),
        ),
        declaration("urn:A", "Class"),
    ];
    let entries = read_all(rows).unwrap();
    assert_eq!(entries.len(), 3);
    assert!(matches!(entries[0].1, Ok(DocumentItem::Ontology(_))));
    assert!(matches!(
        &entries[1].1,
        Err(MappingError::PropertyTyping { property, .. }) if property == "urn:undeclared"
    ));
    assert!(matches!(entries[2].1, Ok(DocumentItem::Axiom(_))));
}

/// Cancellation ends the document stream as a terminal error.
#[test]
fn cancellation_is_terminal() {
    let graph = Graph::new(vec![declaration("urn:A", "Class")]);
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    cancellation.cancel();
    let graph = WithoutLeftoverDetection::new(graph);
    let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
    assert!(matches!(
        run(reader.next()),
        Err(ReadError::Mapping(MappingError::Cancelled))
    ));
}

/// Mapping §3.1.2: "It MUST be possible to match exactly one such pattern
/// [Table 4] to G in exactly one way." A graph without an ontology header
/// is not an ontology document: its axioms stream, then the reader ends
/// with a typed refusal.
#[test]
fn missing_header_ends_with_a_refusal() {
    let rows = vec![declaration("urn:C", "Class")];
    let graph = Graph::new(rows);
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    let graph = WithoutLeftoverDetection::new(graph);
    let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
    assert!(run(reader.next()).unwrap().is_some());
    assert!(matches!(
        run(reader.next()),
        Err(ReadError::Mapping(MappingError::MissingOntologyHeader))
    ));
    assert!(matches!(run(reader.next()), Ok(None)));
}
