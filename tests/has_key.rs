mod support;

use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, read_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression, KeyProperties,
    ObjectPropertyExpression,
};
use rdf_structural_model::{Subject, Term, Triple};
use support::map_axiom;
use support::*;

#[test]
fn mixed_key_round_trips_with_authoritative_property_types() {
    let axiom = Axiom::HasKey {
        class: ClassExpression::named(iri("urn:C")),
        properties: KeyProperties::try_new(
            vec![ObjectPropertyExpression::inverse_of(iri("urn:p"))],
            vec![iri("urn:code")],
        )
        .unwrap(),
        annotations: AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:note"),
            AnnotationValue::Iri(iri("urn:meaning")),
        )]),
    };
    let limits = Limits::default();
    let cancel = CancellationToken::default();
    let mapped = map_axiom(&axiom, iri("urn:scope"), &limits, &cancel).unwrap();
    assert_eq!(mapped.root.subject(), &Subject::Iri(iri("urn:C")));
    assert_eq!(mapped.root.predicate(), &vocab(OWL, "hasKey"));
    let head = subject(mapped.root.object());
    let first = object(&mapped.triples, &head, "first");
    assert!(mapped.triples.contains(&triple(
        subject(first),
        OWL,
        "inverseOf",
        Term::Iri(iri("urn:p")),
    )));
    let second = subject(object(&mapped.triples, &head, "rest"));
    assert_eq!(
        object(&mapped.triples, &second, "first"),
        &Term::Iri(iri("urn:code"))
    );
    assert_eq!(
        object(&mapped.triples, &second, "rest"),
        &Term::Iri(vocab(RDF, "nil"))
    );

    let mut rows = mapped.triples;
    rows.extend([
        declaration("urn:p", "ObjectProperty"),
        declaration("urn:code", "DatatypeProperty"),
    ]);
    assert_eq!(
        run(read_axiom(
            &mapped.root,
            &Graph::new(rows.clone()),
            &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &cancel
        ))
        .unwrap(),
        axiom
    );
    rows.push(declaration("urn:code", "ObjectProperty"));
    assert!(matches!(
        run(read_axiom(&mapped.root, &Graph::new(rows), &owl_rdf_mapping::DocumentDeclarations, &limits, &cancel)),
        Err(ReadError::Mapping(MappingError::PropertyTyping { property, .. })) if property == "urn:code"
    ));
}

#[test]
fn empty_key_is_rejected() {
    let root = triple(
        Subject::Iri(iri("urn:C")),
        OWL,
        "hasKey",
        Term::Iri(vocab(RDF, "nil")),
    );
    assert!(matches!(
        run(read_axiom(
            &root,
            &Graph::new(vec![root.clone()]),
            &owl_rdf_mapping::DocumentDeclarations,
            &Limits::default(),
            &CancellationToken::default()
        )),
        Err(ReadError::Mapping(MappingError::Malformed(
            "key requires at least one property"
        )))
    ));
}

fn subject(term: &Term) -> Subject {
    match term {
        Term::BlankNode(blank) => Subject::BlankNode(blank.clone()),
        _ => panic!("expected blank node"),
    }
}

fn object<'a>(rows: &'a [Triple], subject: &Subject, local: &str) -> &'a Term {
    rows.iter()
        .find(|row| row.subject() == subject && row.predicate() == &vocab(RDF, local))
        .unwrap()
        .object()
}

#[test]
fn key_predicate_is_reserved_for_structural_mapping() {
    use owl_structural_model::Individual;

    let axiom = Axiom::object_property_assertion(
        ObjectPropertyExpression::named(vocab(OWL, "hasKey")),
        Individual::Named(iri("urn:a")),
        Individual::Named(iri("urn:b")),
    );
    assert!(matches!(
        map_axiom(
            &axiom,
            iri("urn:scope"),
            &Limits::default(),
            &CancellationToken::default()
        ),
        Err(MappingError::Unsupported(
            "assertion predicate collides with a structural mapping rule"
        ))
    ));
}
