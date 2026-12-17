//! Property characteristic main triples and graph-local reverse typing.
mod support;

use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, read_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ObjectPropertyExpression,
};
use rdf_structural_model::{Subject, Term, Triple};
use support::map_axiom;
use support::*;

fn characteristic_root(name: &str) -> Triple {
    triple(
        Subject::Iri(iri("urn:p")),
        RDF,
        "type",
        Term::Iri(iri(&format!("{OWL}{name}"))),
    )
}

#[test]
fn all_named_characteristics_round_trip_with_annotations() {
    let p = ObjectPropertyExpression::named(iri("urn:p"));
    let cases = [
        (
            Axiom::functional_object_property(p.clone()),
            "FunctionalProperty",
            "ObjectProperty",
        ),
        (
            Axiom::functional_data_property(iri("urn:p")),
            "FunctionalProperty",
            "DatatypeProperty",
        ),
        (
            Axiom::inverse_functional_object_property(p.clone()),
            "InverseFunctionalProperty",
            "ObjectProperty",
        ),
        (
            Axiom::reflexive_object_property(p.clone()),
            "ReflexiveProperty",
            "ObjectProperty",
        ),
        (
            Axiom::irreflexive_object_property(p.clone()),
            "IrreflexiveProperty",
            "ObjectProperty",
        ),
        (
            Axiom::symmetric_object_property(p.clone()),
            "SymmetricProperty",
            "ObjectProperty",
        ),
        (
            Axiom::asymmetric_object_property(p.clone()),
            "AsymmetricProperty",
            "ObjectProperty",
        ),
        (
            Axiom::transitive_object_property(p),
            "TransitiveProperty",
            "ObjectProperty",
        ),
    ];
    for (axiom, class, property_type) in cases {
        let axiom: Axiom = axiom.with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:annotation"),
            AnnotationValue::Iri(iri("urn:value")),
        )]));
        let limits = Limits::default();
        let cancel = CancellationToken::default();
        let mapped = map_axiom(&axiom, iri("urn:scope"), &limits, &cancel).unwrap();
        assert_eq!(mapped.root, characteristic_root(class));
        let mut rows = mapped.triples;
        rows.push(declaration("urn:p", property_type));
        assert_eq!(
            run(read_axiom(
                &mapped.root,
                &Graph::new(rows),
                &owl_rdf_mapping::DocumentDeclarations,
                &limits,
                &cancel
            ))
            .unwrap(),
            axiom
        );
    }
}

#[test]
fn reverse_refuses_untyped_conflicting_or_wrong_property_kinds() {
    for (class, types) in [
        ("FunctionalProperty", &[][..]),
        (
            "FunctionalProperty",
            &["ObjectProperty", "DatatypeProperty"][..],
        ),
        ("SymmetricProperty", &["DatatypeProperty"][..]),
    ] {
        let root = characteristic_root(class);
        let mut rows = vec![root.clone()];
        rows.extend(types.iter().map(|kind| declaration("urn:p", kind)));
        let error = run(read_axiom(
            &root,
            &Graph::new(rows),
            &owl_rdf_mapping::DocumentDeclarations,
            &Limits::default(),
            &CancellationToken::default(),
        ))
        .unwrap_err();
        assert!(
            matches!(
                error,
                ReadError::Mapping(MappingError::PropertyTyping { .. })
            ),
            "{error:?}"
        );
    }
}

#[test]
fn inverse_object_characteristics_round_trip_through_expression_nodes() {
    let p = ObjectPropertyExpression::inverse_of(iri("urn:p"));
    for (axiom, class) in [
        (
            Axiom::functional_object_property(p.clone()),
            "FunctionalProperty",
        ),
        (
            Axiom::inverse_functional_object_property(p.clone()),
            "InverseFunctionalProperty",
        ),
        (
            Axiom::reflexive_object_property(p.clone()),
            "ReflexiveProperty",
        ),
        (
            Axiom::irreflexive_object_property(p.clone()),
            "IrreflexiveProperty",
        ),
        (
            Axiom::symmetric_object_property(p.clone()),
            "SymmetricProperty",
        ),
        (
            Axiom::asymmetric_object_property(p.clone()),
            "AsymmetricProperty",
        ),
        (Axiom::transitive_object_property(p), "TransitiveProperty"),
    ] {
        let axiom: Axiom = axiom.with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:note"),
            AnnotationValue::Iri(iri("urn:meaning")),
        )]));
        let limits = Limits::default();
        let cancel = CancellationToken::default();
        let mapped = map_axiom(&axiom, iri("urn:scope"), &limits, &cancel).unwrap();
        assert!(matches!(mapped.root.subject(), Subject::BlankNode(_)));
        assert_eq!(
            mapped.root.object(),
            &Term::Iri(iri(&format!("{OWL}{class}")))
        );
        let inverse = triple(
            mapped.root.subject().clone(),
            OWL,
            "inverseOf",
            Term::Iri(iri("urn:p")),
        );
        assert!(mapped.triples.contains(&inverse));
        let mut rows = mapped.triples;
        rows.push(declaration("urn:p", "ObjectProperty"));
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
        rows.push(declaration("urn:p", "DatatypeProperty"));
        assert!(matches!(
            run(read_axiom(
                &mapped.root,
                &Graph::new(rows),
                &owl_rdf_mapping::DocumentDeclarations,
                &limits,
                &cancel
            )),
            Err(ReadError::Mapping(MappingError::PropertyTyping { .. }))
        ));
    }
}
