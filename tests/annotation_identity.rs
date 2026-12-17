//! Refuse annotation structures whose RDF set projection loses distinctions.
mod support;
use owl_rdf_mapping::{CancellationToken, Limits, MappingError, read_axiom};
use owl_structural_model::{Annotation, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression};
use support::map_axiom;
use support::*;
fn bare() -> Annotation {
    Annotation::new(iri("urn:p"), AnnotationValue::Iri(iri("urn:v")))
}
fn annotated() -> Annotation {
    bare().with_annotations(AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:nested"),
        AnnotationValue::Iri(iri("urn:source")),
    )]))
}
fn axiom(annotations: Vec<Annotation>) -> Axiom {
    Axiom::sub_class_of(
        ClassExpression::named(iri("urn:A")),
        ClassExpression::named(iri("urn:B")),
    )
    .with_annotations(AxiomAnnotations::new(annotations))
}
#[test]
fn sibling_annotation_identity_collisions_are_refused_before_projection() {
    let different = bare().with_annotations(AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:different"),
        AnnotationValue::Iri(iri("urn:source")),
    )]));
    for values in [vec![bare(), annotated()], vec![annotated(), different]] {
        let result = map_axiom(
            &axiom(values),
            iri("urn:s"),
            &Limits::default(),
            &CancellationToken::default(),
        );
        assert!(
            matches!(result, Err(MappingError::Unsupported(_))),
            "{result:?}"
        );
    }
}
#[test]
fn nested_sibling_identity_collisions_are_also_refused() {
    let outer = Annotation::new(iri("urn:outer"), AnnotationValue::Iri(iri("urn:v")))
        .with_annotations(AxiomAnnotations::new(vec![bare(), annotated()]));
    assert!(matches!(
        map_axiom(
            &axiom(vec![outer]),
            iri("urn:s"),
            &Limits::default(),
            &CancellationToken::default()
        ),
        Err(MappingError::Unsupported(_))
    ));
}
#[test]
fn exact_duplicate_annotations_do_not_create_ambiguous_descriptors() {
    let a = axiom(vec![annotated(), annotated()]);
    let result = map_axiom(
        &a,
        iri("urn:s"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    let decoded = run(read_axiom(
        &result.root,
        &Graph::new(result.triples),
        &owl_rdf_mapping::DocumentDeclarations,
        &Limits::default(),
        &CancellationToken::default(),
    ))
    .unwrap();
    assert_eq!(decoded, a);
}
