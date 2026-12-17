mod support;

use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, read_axiom};
use owl_structural_model::{Annotation, AnnotationValue, Axiom, AxiomAnnotations};
use rdf_structural_model::{Subject, Term};
use support::map_axiom;
use support::*;

#[test]
fn annotation_property_schema_round_trips_with_axiom_annotations() {
    let datatype = "http://www.w3.org/2001/XMLSchema#string";
    for (axiom, predicate, target) in [
        (
            Axiom::SubAnnotationPropertyOf {
                sub_property: iri("urn:annotation"),
                super_property: iri("urn:super"),
                annotations: Default::default(),
            },
            "subPropertyOf",
            "urn:super",
        ),
        (
            Axiom::AnnotationPropertyDomain {
                property: iri("urn:annotation"),
                domain: iri("urn:untyped"),
                annotations: Default::default(),
            },
            "domain",
            "urn:untyped",
        ),
        (
            Axiom::AnnotationPropertyRange {
                property: iri("urn:annotation"),
                range: iri(datatype),
                annotations: Default::default(),
            },
            "range",
            datatype,
        ),
    ] {
        let axiom = axiom.with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:note"),
            AnnotationValue::Iri(iri("urn:note-value")),
        )]));
        let limits = Limits::default();
        let cancel = CancellationToken::default();
        let mapped = map_axiom(&axiom, iri("urn:scope"), &limits, &cancel).unwrap();
        assert_eq!(
            mapped.root,
            triple(
                Subject::Iri(iri("urn:annotation")),
                RDFS,
                predicate,
                Term::Iri(iri(target))
            )
        );
        let mut rows = mapped.triples;
        rows.extend([
            declaration("urn:annotation", "AnnotationProperty"),
            declaration("urn:super", "AnnotationProperty"),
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
        rows.push(declaration("urn:annotation", "ObjectProperty"));
        assert!(matches!(
            run(read_axiom(&mapped.root, &Graph::new(rows), &owl_rdf_mapping::DocumentDeclarations, &limits, &cancel)),
            Err(ReadError::Mapping(MappingError::PropertyTyping { property, .. })) if property == "urn:annotation"
        ));
    }
}
