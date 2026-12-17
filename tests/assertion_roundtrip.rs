//! W3C Table 1 positive assertions, explicit reverse typing and canonical inverse form.
mod support;
use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, read_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression, Entity, Individual,
    ObjectPropertyExpression,
};
use rdf_structural_model::{BlankNodeId, Literal, Subject, Term, Triple};
use support::map_axiom;
use support::*;
fn class() -> Axiom {
    Axiom::class_assertion(
        ClassExpression::named(iri("urn:C")),
        Individual::named(iri("urn:a")),
    )
}
fn object(inverse: bool) -> Axiom {
    Axiom::object_property_assertion(
        if inverse {
            ObjectPropertyExpression::inverse_of(iri("urn:p"))
        } else {
            ObjectPropertyExpression::named(iri("urn:p"))
        },
        Individual::named(iri("urn:a")),
        Individual::named(iri("urn:b")),
    )
}
fn data(value: Literal) -> Axiom {
    Axiom::data_property_assertion(iri("urn:d"), Individual::named(iri("urn:a")), value)
}
fn decode(root: &Triple, rows: Vec<Triple>) -> Result<Axiom, ReadError<std::convert::Infallible>> {
    run(read_axiom(
        root,
        &Graph::new(rows),
        &owl_rdf_mapping::DocumentDeclarations,
        &Limits::default(),
        &CancellationToken::default(),
    ))
}
fn mapped(a: &Axiom) -> (Triple, Vec<Triple>) {
    let m = map_axiom(
        a,
        iri("urn:fresh"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    let mut rows = m.triples;
    rows.extend([
        declaration("urn:C", "Class"),
        declaration("urn:p", "ObjectProperty"),
        declaration("urn:d", "DatatypeProperty"),
    ]);
    (m.root, rows)
}
#[test]
fn named_positive_assertions_follow_independent_w3c_main_triples() {
    for (a, expected) in [
        (
            class(),
            triple(
                Subject::Iri(iri("urn:a")),
                RDF,
                "type",
                Term::Iri(iri("urn:C")),
            ),
        ),
        (
            object(false),
            Triple::new(
                Subject::Iri(iri("urn:a")),
                iri("urn:p"),
                Term::Iri(iri("urn:b")),
            ),
        ),
        (
            data(Literal::string("exact\ntext")),
            Triple::new(
                Subject::Iri(iri("urn:a")),
                iri("urn:d"),
                Term::Literal(Literal::string("exact\ntext")),
            ),
        ),
    ] {
        let (root, rows) = mapped(&a);
        assert_eq!(root, expected);
        assert_eq!(decode(&root, rows).unwrap(), a);
    }
}
#[test]
fn inverse_assertion_roundtrip_returns_named_property_with_swapped_endpoints() {
    let (root, rows) = mapped(&object(true));
    assert_eq!(
        root,
        Triple::new(
            Subject::Iri(iri("urn:b")),
            iri("urn:p"),
            Term::Iri(iri("urn:a"))
        )
    );
    let expected: Axiom = Axiom::object_property_assertion(
        ObjectPropertyExpression::named(iri("urn:p")),
        Individual::named(iri("urn:b")),
        Individual::named(iri("urn:a")),
    );
    assert_eq!(decode(&root, rows).unwrap(), expected);
}
#[test]
fn annotated_assertions_keep_annotations_and_actual_main_target() {
    let annotations = AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:note"),
        AnnotationValue::Literal(Literal::string("source")),
    )]);
    for a in [class(), object(false), data(Literal::string("value"))] {
        let a = a.with_annotations(annotations.clone());
        let (root, rows) = mapped(&a);
        assert!(rows.iter().any(
            |t| t.predicate() == &vocab(OWL, "annotatedTarget") && t.object() == root.object()
        ));
        assert_eq!(decode(&root, rows).unwrap(), a);
    }
}
#[test]
fn class_assertions_support_complex_restriction_expressions() {
    let a: Axiom = Axiom::class_assertion(
        ClassExpression::object_some_values_from(
            ObjectPropertyExpression::named(iri("urn:p")),
            ClassExpression::named(iri("urn:C")),
        ),
        Individual::named(iri("urn:a")),
    );
    let (root, rows) = mapped(&a);
    assert!(matches!(root.object(), Term::BlankNode(_)));
    assert_eq!(decode(&root, rows).unwrap(), a);
}
#[test]
fn class_declaration_context_is_required_and_datatype_conflicts_fail() {
    let root = triple(
        Subject::Iri(iri("urn:a")),
        RDF,
        "type",
        Term::Iri(iri("urn:C")),
    );
    for types in [
        vec![],
        vec![triple(
            Subject::Iri(iri("urn:C")),
            RDF,
            "type",
            Term::Iri(vocab(RDFS, "Datatype")),
        )],
        vec![
            declaration("urn:C", "Class"),
            triple(
                Subject::Iri(iri("urn:C")),
                RDF,
                "type",
                Term::Iri(vocab(RDFS, "Datatype")),
            ),
        ],
    ] {
        let mut rows = vec![root.clone()];
        rows.extend(types);
        assert!(decode(&root, rows).is_err());
    }
    for name in [vocab(OWL, "Thing"), vocab(OWL, "Nothing")] {
        let root = triple(
            Subject::Iri(iri("urn:a")),
            RDF,
            "type",
            Term::Iri(name.clone()),
        );
        assert_eq!(
            decode(&root, vec![root.clone()]).unwrap(),
            Axiom::class_assertion(
                ClassExpression::named(name),
                Individual::named(iri("urn:a"))
            )
        );
    }
}
#[test]
fn property_typing_and_object_literal_positions_are_not_guessed() {
    for (predicate, value) in [
        ("urn:p", Term::Iri(iri("urn:b"))),
        ("urn:p", Term::Literal(Literal::string("bad"))),
        ("urn:d", Term::Iri(iri("urn:b"))),
    ] {
        let root = Triple::new(Subject::Iri(iri("urn:a")), iri(predicate), value);
        assert!(decode(&root, vec![root.clone()]).is_err());
        let mut rows = vec![
            root.clone(),
            declaration(
                predicate,
                if predicate == "urn:p" {
                    "ObjectProperty"
                } else {
                    "DatatypeProperty"
                },
            ),
        ];
        if !matches!(root.object(), Term::Iri(_)) || predicate == "urn:d" {
            assert!(decode(&root, rows.clone()).is_err());
        }
        rows.push(declaration(predicate, "AnnotationProperty"));
        assert!(decode(&root, rows).is_err());
    }
    let root = Triple::new(
        Subject::Iri(iri("urn:a")),
        iri("urn:p"),
        Term::Iri(iri("urn:b")),
    );
    assert!(
        decode(
            &root,
            vec![
                root.clone(),
                declaration("urn:p", "ObjectProperty"),
                declaration("urn:p", "DatatypeProperty")
            ]
        )
        .is_err()
    );
}
#[test]
fn declaration_iri_collisions_are_explicitly_refused_and_declarations_still_decode() {
    for (ns, local) in [
        (OWL, "Class"),
        (OWL, "ObjectProperty"),
        (OWL, "DatatypeProperty"),
        (OWL, "AnnotationProperty"),
        (OWL, "NamedIndividual"),
        (RDFS, "Datatype"),
    ] {
        let a: Axiom = Axiom::class_assertion(
            ClassExpression::named(vocab(ns, local)),
            Individual::named(iri("urn:a")),
        );
        assert!(matches!(
            map_axiom(
                &a,
                iri("urn:s"),
                &Limits::default(),
                &CancellationToken::default()
            ),
            Err(MappingError::Unsupported(_))
        ));
    }
    let a: Axiom = Axiom::declaration(Entity::class(iri("urn:C")));
    let (root, rows) = mapped(&a);
    assert_eq!(decode(&root, rows).unwrap(), a);
}
#[test]
fn assertion_predicates_that_collide_with_main_mapping_rules_are_refused() {
    for p in [
        vocab(RDF, "type"),
        vocab(RDFS, "subClassOf"),
        vocab(OWL, "propertyChainAxiom"),
        vocab(OWL, "equivalentClass"),
    ] {
        let a: Axiom = Axiom::object_property_assertion(
            ObjectPropertyExpression::named(p),
            Individual::named(iri("urn:a")),
            Individual::named(iri("urn:b")),
        );
        assert!(matches!(
            map_axiom(
                &a,
                iri("urn:s"),
                &Limits::default(),
                &CancellationToken::default()
            ),
            Err(MappingError::Unsupported(_))
        ));
    }
}
#[test]
fn anonymous_assertion_individuals_keep_scoped_identity_and_inverse_endpoints() {
    let blank = BlankNodeId::try_new(iri("urn:doc"), "a".to_owned()).unwrap();
    let other = BlankNodeId::try_new(iri("urn:other"), "a".to_owned()).unwrap();
    let person = Individual::anonymous(blank.clone());
    let target = Individual::anonymous(other.clone());
    let class = Axiom::class_assertion(ClassExpression::named(iri("urn:C")), person.clone());
    let data =
        Axiom::data_property_assertion(iri("urn:d"), person.clone(), Literal::string("value"));
    for axiom in [class, data] {
        let (root, rows) = mapped(&axiom);
        assert_eq!(root.subject(), &Subject::BlankNode(blank.clone()));
        assert_eq!(decode(&root, rows).unwrap(), axiom);
    }

    let annotations = AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:note"),
        AnnotationValue::Iri(iri("urn:evidence")),
    )]);
    let inverse = Axiom::object_property_assertion(
        ObjectPropertyExpression::inverse_of(iri("urn:p")),
        person.clone(),
        target.clone(),
    )
    .with_annotations(annotations.clone());
    let (root, rows) = mapped(&inverse);
    assert_eq!(
        root,
        Triple::new(
            Subject::BlankNode(other),
            iri("urn:p"),
            Term::BlankNode(blank)
        )
    );
    assert_eq!(
        decode(&root, rows).unwrap(),
        Axiom::object_property_assertion(
            ObjectPropertyExpression::named(iri("urn:p")),
            target,
            person,
        )
        .with_annotations(annotations)
    );
}
