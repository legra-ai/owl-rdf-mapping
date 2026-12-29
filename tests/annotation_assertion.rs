mod support;

use owl_rdf_mapping::{
    CancellationToken, LimitReached, Limits, MappingError, ReadError, read_axiom,
};
use owl_structural_model::{
    Annotation, AnnotationSubject, AnnotationValue, Axiom, AxiomAnnotations,
};
use rdf_structural_model::{BlankNodeId, Literal, Subject, Term, Triple};
use std::num::NonZeroUsize;
use support::map_axiom;
use support::*;

/// Less than any axiom takes with a term of this many bytes.
const AXIOM: NonZeroUsize = NonZeroUsize::new(1024).unwrap();

#[test]
fn maps_standalone_annotations_with_connected_nested_annotations() {
    let blank = BlankNodeId::try_new(iri("urn:document"), "subject".to_owned()).unwrap();
    let property = iri("urn:annotation");
    let note = Annotation::new(iri("urn:note"), AnnotationValue::Iri(iri("urn:source")))
        .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:detail"),
            AnnotationValue::Literal(Literal::string("detail")),
        )]));
    for (subject, rdf_subject, value, rdf_value) in [
        (
            AnnotationSubject::AnonymousIndividual(blank.clone()),
            Subject::BlankNode(blank.clone()),
            AnnotationValue::Literal(Literal::string("label")),
            Term::Literal(Literal::string("label")),
        ),
        (
            AnnotationSubject::Iri(iri("urn:entity")),
            Subject::Iri(iri("urn:entity")),
            AnnotationValue::AnonymousIndividual(blank.clone()),
            Term::BlankNode(blank.clone()),
        ),
        (
            AnnotationSubject::Iri(iri("urn:entity")),
            Subject::Iri(iri("urn:entity")),
            AnnotationValue::Iri(iri("urn:target")),
            Term::Iri(iri("urn:target")),
        ),
    ] {
        let axiom = Axiom::AnnotationAssertion {
            property: property.clone(),
            subject,
            value,
            annotations: AxiomAnnotations::new(vec![note.clone()]),
        };
        let limits = Limits::default();
        let cancel = CancellationToken::default();
        let mapped = map_axiom(&axiom, iri("urn:fresh"), &limits, &cancel).unwrap();
        assert_eq!(
            mapped.root,
            Triple::new(rdf_subject, property.clone(), rdf_value)
        );
        let mut rows = mapped.triples;
        let read = |rows, limits: &Limits| {
            run(read_axiom(
                &mapped.root,
                &Graph::new(rows),
                &owl_rdf_mapping::DocumentDeclarations,
                limits,
                &cancel,
            ))
        };
        assert!(matches!(
            read(rows.clone(), &limits),
            Err(ReadError::Mapping(MappingError::PropertyTyping { .. }))
        ));
        rows.push(declaration("urn:annotation", "AnnotationProperty"));
        assert_eq!(read(rows.clone(), &limits).unwrap(), axiom);
        assert!(matches!(
            read(
                rows.clone(),
                &Limits {
                    axiom_bytes: AXIOM,
                    ..limits
                }
            ),
            Err(ReadError::Mapping(MappingError::Limit(
                LimitReached::AxiomBytes(AXIOM)
            )))
        ));
        rows.push(declaration("urn:annotation", "DatatypeProperty"));
        assert!(matches!(
            read(rows, &limits),
            Err(ReadError::Mapping(MappingError::PropertyTyping { .. }))
        ));
    }
}

#[test]
fn refuses_structural_predicates_and_oversized_scoped_blanks() {
    let limits = Limits::default();
    let cancel = CancellationToken::default();
    let subject = AnnotationSubject::AnonymousIndividual(
        BlankNodeId::try_new(iri("urn:document"), "x".repeat(AXIOM.get())).unwrap(),
    );
    for predicate in [
        "http://www.w3.org/2000/01/rdf-schema#domain",
        "http://www.w3.org/2002/07/owl#annotatedSource",
    ] {
        let axiom = Axiom::AnnotationAssertion {
            property: iri(predicate),
            subject: subject.clone(),
            value: AnnotationValue::Iri(iri("urn:target")),
            annotations: Default::default(),
        };
        assert!(matches!(
            map_axiom(&axiom, iri("urn:fresh"), &limits, &cancel),
            Err(MappingError::Unsupported(_))
        ));
    }
    let axiom = Axiom::AnnotationAssertion {
        property: iri("urn:note"),
        subject,
        value: AnnotationValue::Iri(iri("urn:target")),
        annotations: Default::default(),
    };
    assert!(matches!(
        map_axiom(
            &axiom,
            iri("urn:fresh"),
            &Limits {
                axiom_bytes: AXIOM,
                ..limits
            },
            &cancel
        ),
        Err(MappingError::Limit(LimitReached::AxiomBytes(AXIOM)))
    ));
}
