//! Reverse-mapping regressions found by the FIBO imports-closure harness.
mod support;

use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, read_axiom};
use owl_structural_model::{
    AnnotationSubject, AnnotationValue, Axiom, ClassExpression, Individual,
    ObjectPropertyExpression,
};
use rdf_structural_model::{BlankNodeId, Literal, Subject, Term, Triple};
use support::*;

fn blank(label: &str) -> BlankNodeId {
    BlankNodeId::try_new(iri("urn:document"), label.to_owned()).unwrap()
}

fn read(root: &Triple, rows: Vec<Triple>) -> Result<Axiom, ReadError<std::convert::Infallible>> {
    run(read_axiom(
        root,
        &Graph::new(rows),
        &owl_rdf_mapping::DocumentDeclarations,
        &Limits::default(),
        &CancellationToken::default(),
    ))
}

/// OWL 2 Structural Specification §5.8.1 / Mapping §3: the built-in
/// annotation properties are implicitly declared in every ontology.
#[test]
fn built_in_annotation_properties_need_no_declaration() {
    for (ns, local) in [
        (RDFS, "label"),
        (RDFS, "comment"),
        (RDFS, "seeAlso"),
        (RDFS, "isDefinedBy"),
        (OWL, "deprecated"),
        (OWL, "versionInfo"),
        (OWL, "priorVersion"),
        (OWL, "backwardCompatibleWith"),
        (OWL, "incompatibleWith"),
    ] {
        let root = triple(
            Subject::Iri(iri("urn:entity")),
            ns,
            local,
            Term::Literal(Literal::string("text")),
        );
        assert_eq!(
            read(&root, vec![root.clone()]).unwrap(),
            Axiom::AnnotationAssertion {
                property: vocab(ns, local),
                subject: AnnotationSubject::Iri(iri("urn:entity")),
                value: AnnotationValue::Literal(Literal::string("text")),
                annotations: Default::default(),
            },
            "{ns}{local}"
        );
    }
}

/// Mapping §3.2.5 Table 16: `x owl:equivalentClass y` between class
/// expressions is an EquivalentClasses axiom, not a datatype definition.
#[test]
fn equivalent_class_between_class_expressions() {
    let class = Subject::Iri(iri("urn:A"));
    let restriction = blank("r");
    let root = triple(
        class.clone(),
        OWL,
        "equivalentClass",
        Term::BlankNode(restriction.clone()),
    );
    let node = Subject::BlankNode(restriction);
    let rows = vec![
        root.clone(),
        declaration("urn:A", "Class"),
        declaration("urn:p", "ObjectProperty"),
        declaration("urn:B", "Class"),
        triple(
            node.clone(),
            RDF,
            "type",
            Term::Iri(vocab(OWL, "Restriction")),
        ),
        triple(node.clone(), OWL, "onProperty", Term::Iri(iri("urn:p"))),
        triple(node, OWL, "someValuesFrom", Term::Iri(iri("urn:B"))),
    ];
    assert_eq!(
        read(&root, rows).unwrap(),
        Axiom::equivalent_classes(vec![
            ClassExpression::named(iri("urn:A")),
            ClassExpression::object_some_values_from(
                ObjectPropertyExpression::named(iri("urn:p")),
                ClassExpression::named(iri("urn:B")),
            ),
        ])
        .unwrap()
    );
}

#[test]
fn equivalent_class_to_an_enumeration() {
    let class = Subject::Iri(iri("urn:Status"));
    let one_of = blank("e");
    let first = blank("l1");
    let second = blank("l2");
    let root = triple(
        class,
        OWL,
        "equivalentClass",
        Term::BlankNode(one_of.clone()),
    );
    let rows = vec![
        root.clone(),
        declaration("urn:Status", "Class"),
        triple(
            Subject::BlankNode(one_of.clone()),
            RDF,
            "type",
            Term::Iri(vocab(OWL, "Class")),
        ),
        triple(
            Subject::BlankNode(one_of),
            OWL,
            "oneOf",
            Term::BlankNode(first.clone()),
        ),
        triple(
            Subject::BlankNode(first.clone()),
            RDF,
            "first",
            Term::Iri(iri("urn:active")),
        ),
        triple(
            Subject::BlankNode(first),
            RDF,
            "rest",
            Term::BlankNode(second.clone()),
        ),
        triple(
            Subject::BlankNode(second.clone()),
            RDF,
            "first",
            Term::Iri(iri("urn:inactive")),
        ),
        triple(
            Subject::BlankNode(second),
            RDF,
            "rest",
            Term::Iri(vocab(RDF, "nil")),
        ),
    ];
    assert_eq!(
        read(&root, rows).unwrap(),
        Axiom::equivalent_classes(vec![
            ClassExpression::named(iri("urn:Status")),
            ClassExpression::object_one_of(vec![
                Individual::Named(iri("urn:active")),
                Individual::Named(iri("urn:inactive")),
            ])
            .unwrap(),
        ])
        .unwrap()
    );
}

/// Mapping §3.2.4: `x rdf:type C` is a class assertion only when `C` is
/// declared as a class. An undeclared class is a typed typing refusal.
#[test]
fn class_assertion_on_an_undeclared_class_is_a_typed_refusal() {
    let root = triple(
        Subject::Iri(iri("urn:x")),
        RDF,
        "type",
        Term::Iri(iri("urn:Undeclared")),
    );
    assert!(matches!(
        read(&root, vec![root.clone()]),
        Err(ReadError::Mapping(MappingError::ClassTyping(class))) if class == "urn:Undeclared"
    ));
}

/// Mapping §3.2.4: a restriction node matches one pattern; two distinct
/// `owl:someValuesFrom` values make it ambiguous, named by predicate.
#[test]
fn restriction_with_two_fillers_is_a_typed_ambiguity() {
    let restriction = blank("r");
    let node = Subject::BlankNode(restriction.clone());
    let root = triple(
        Subject::Iri(iri("urn:A")),
        RDFS,
        "subClassOf",
        Term::BlankNode(restriction),
    );
    let rows = vec![
        root.clone(),
        declaration("urn:A", "Class"),
        declaration("urn:B", "Class"),
        declaration("urn:C", "Class"),
        declaration("urn:p", "ObjectProperty"),
        triple(
            node.clone(),
            RDF,
            "type",
            Term::Iri(vocab(OWL, "Restriction")),
        ),
        triple(node.clone(), OWL, "onProperty", Term::Iri(iri("urn:p"))),
        triple(node.clone(), OWL, "someValuesFrom", Term::Iri(iri("urn:B"))),
        triple(node, OWL, "someValuesFrom", Term::Iri(iri("urn:C"))),
    ];
    assert!(matches!(
        read(&root, rows),
        Err(ReadError::Mapping(MappingError::Ambiguous(predicate)))
            if predicate == "http://www.w3.org/2002/07/owl#someValuesFrom"
    ));
}

/// Mapping §3.2.3: `DR(x)` for an IRI `x` requires `x` declared as a
/// datatype. An undeclared datatype is a typed typing refusal.
#[test]
fn data_range_on_an_undeclared_datatype_is_a_typed_refusal() {
    let restriction = blank("r");
    let node = Subject::BlankNode(restriction.clone());
    let root = triple(
        Subject::Iri(iri("urn:A")),
        RDFS,
        "subClassOf",
        Term::BlankNode(restriction),
    );
    let rows = vec![
        root.clone(),
        declaration("urn:A", "Class"),
        declaration("urn:p", "DatatypeProperty"),
        triple(
            node.clone(),
            RDF,
            "type",
            Term::Iri(vocab(OWL, "Restriction")),
        ),
        triple(node.clone(), OWL, "onProperty", Term::Iri(iri("urn:p"))),
        triple(node, OWL, "someValuesFrom", Term::Iri(iri("urn:Text"))),
    ];
    assert!(matches!(
        read(&root, rows),
        Err(ReadError::Mapping(MappingError::DatatypeTyping(datatype))) if datatype == "urn:Text"
    ));
}

/// The n-ary `owl:AllDifferent` and `owl:AllDisjointProperties` axiom forms
/// are outside the supported slice; they are refused as unsupported axiom
/// families, never misread as class assertions.
#[test]
fn unsupported_n_ary_axiom_types_are_not_class_assertions() {
    for kind in ["AllDifferent", "AllDisjointProperties"] {
        let root = triple(
            Subject::BlankNode(blank("x")),
            RDF,
            "type",
            Term::Iri(vocab(OWL, kind)),
        );
        assert!(
            matches!(
                read(&root, vec![root.clone()]),
                Err(ReadError::Mapping(MappingError::Unsupported(_)))
            ),
            "{kind}"
        );
    }
}
