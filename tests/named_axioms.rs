use iri_rfc3987::Iri;
use owl_rdf_mapping::{MapError, map_named_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, AxiomKind, ClassExpression,
    ClassExpressionKind, Entity, EntityKind, Individual, ObjectPropertyExpression,
};
use rdf_structural_model::{Literal, Subject, Term, Triple};

fn iri(value: &str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).unwrap()
}

fn named_triple(subject: &str, predicate: &str, object: &str) -> Triple {
    Triple::new(
        Subject::Iri(iri(subject)),
        iri(predicate),
        Term::Iri(iri(object)),
    )
}

#[test]
fn follows_every_named_declaration_mapping_row() {
    // OWL 2 Mapping to RDF Graphs, Second Edition, Table 1.
    for (kind, expected_type) in [
        (EntityKind::Class, "http://www.w3.org/2002/07/owl#Class"),
        (
            EntityKind::ObjectProperty,
            "http://www.w3.org/2002/07/owl#ObjectProperty",
        ),
        (
            EntityKind::DataProperty,
            "http://www.w3.org/2002/07/owl#DatatypeProperty",
        ),
        (
            EntityKind::AnnotationProperty,
            "http://www.w3.org/2002/07/owl#AnnotationProperty",
        ),
        (
            EntityKind::NamedIndividual,
            "http://www.w3.org/2002/07/owl#NamedIndividual",
        ),
        (
            EntityKind::Datatype,
            "http://www.w3.org/2000/01/rdf-schema#Datatype",
        ),
    ] {
        let axiom: Axiom = Axiom::declaration(Entity::new(kind, iri("urn:entity")));
        let mapped = map_named_axiom(&axiom, ()).unwrap();
        assert_eq!(
            mapped.triple,
            named_triple(
                "urn:entity",
                "http://www.w3.org/1999/02/22-rdf-syntax-ns#type",
                expected_type,
            )
        );
    }
}

#[test]
fn maps_named_subclass_and_preserves_distinct_origins() {
    #[derive(Debug, PartialEq, Eq)]
    struct Origin {
        document: Iri<String>,
        axiom_number: u32,
    }
    let axiom: Axiom = Axiom::sub_class_of(
        ClassExpression::named(iri("urn:Child")),
        ClassExpression::named(iri("urn:Person")),
    );
    let left = map_named_axiom(
        &axiom,
        Origin {
            document: iri("urn:one"),
            axiom_number: 9,
        },
    )
    .unwrap();
    let right = map_named_axiom(
        &axiom,
        Origin {
            document: iri("urn:two"),
            axiom_number: 12,
        },
    )
    .unwrap();
    assert_eq!(left.triple, right.triple);
    assert_eq!(
        left.triple,
        named_triple(
            "urn:Child",
            "http://www.w3.org/2000/01/rdf-schema#subClassOf",
            "urn:Person"
        ),
    );
    assert_eq!(
        left.origin,
        Origin {
            document: iri("urn:one"),
            axiom_number: 9
        }
    );
    assert_eq!(
        right.origin,
        Origin {
            document: iri("urn:two"),
            axiom_number: 12
        }
    );
}

#[test]
fn refuses_annotations_complex_expressions_and_other_axiom_families() {
    let annotated: Axiom = Axiom::declaration(Entity::class(iri("urn:C"))).with_annotations(
        AxiomAnnotations::new(vec![Annotation::new(
            iri("http://www.w3.org/2000/01/rdf-schema#comment"),
            AnnotationValue::Literal(Literal::string("keep this")),
        )]),
    );
    assert_eq!(
        map_named_axiom(&annotated, ()).unwrap_err(),
        MapError::Annotations {
            kind: AxiomKind::Declaration
        }
    );

    let complement =
        ClassExpression::ObjectComplementOf(Box::new(ClassExpression::named(iri("urn:C"))));
    let subclass: Axiom = Axiom::sub_class_of(ClassExpression::named(iri("urn:B")), complement);
    assert_eq!(
        map_named_axiom(&subclass, ()).unwrap_err(),
        MapError::ComplexSuperclass {
            kind: ClassExpressionKind::ObjectComplementOf
        }
    );

    let complex_subclass: Axiom = Axiom::sub_class_of(
        ClassExpression::ObjectComplementOf(Box::new(ClassExpression::named(iri("urn:B")))),
        ClassExpression::named(iri("urn:C")),
    );
    assert_eq!(
        map_named_axiom(&complex_subclass, ()).unwrap_err(),
        MapError::ComplexSubclass {
            kind: ClassExpressionKind::ObjectComplementOf,
        }
    );

    let equivalent: Axiom = Axiom::EquivalentClasses {
        classes: owl_structural_model::OperandSet::try_new(vec![
            ClassExpression::named(iri("urn:A")),
            ClassExpression::named(iri("urn:B")),
        ])
        .unwrap(),
        annotations: AxiomAnnotations::empty(),
    };
    assert_eq!(
        map_named_axiom(&equivalent, ()).unwrap_err(),
        MapError::AxiomFamily {
            kind: AxiomKind::EquivalentClasses
        }
    );
}

#[test]
fn maps_named_class_assertion_to_one_type_triple() {
    // OWL 2 Mapping to RDF Graphs, Second Edition, Table 1.
    let axiom: Axiom = Axiom::class_assertion(
        ClassExpression::named(iri("urn:Doctor")),
        Individual::named(iri("urn:Alice")),
    );
    let mapped = map_named_axiom(&axiom, 13).unwrap();
    assert_eq!(mapped.origin, 13);
    assert_eq!(
        mapped.triple,
        named_triple(
            "urn:Alice",
            "http://www.w3.org/1999/02/22-rdf-syntax-ns#type",
            "urn:Doctor",
        )
    );
}

#[test]
fn maps_named_object_property_assertions_in_both_property_directions() {
    // The inverse assertion row exchanges the endpoints of the named predicate.
    let named: Axiom = Axiom::object_property_assertion(
        ObjectPropertyExpression::named(iri("urn:knows")),
        Individual::named(iri("urn:Alice")),
        Individual::named(iri("urn:Bob")),
    );
    let inverse: Axiom = Axiom::object_property_assertion(
        ObjectPropertyExpression::inverse_of(iri("urn:knows")),
        Individual::named(iri("urn:Bob")),
        Individual::named(iri("urn:Alice")),
    );
    let first = map_named_axiom(&named, "forward").unwrap();
    let second = map_named_axiom(&inverse, "inverse").unwrap();
    let expected = named_triple("urn:Alice", "urn:knows", "urn:Bob");
    assert_eq!(first.triple, expected);
    assert_eq!(second.triple, expected);
    assert_ne!(first.origin, second.origin);
}

#[test]
fn refuses_assertions_that_need_anonymous_nodes_or_complex_class_mapping() {
    let anonymous_type: Axiom<Literal, ()> = Axiom::class_assertion(
        ClassExpression::named(iri("urn:Doctor")),
        Individual::anonymous(()),
    );
    let anonymous_target: Axiom<Literal, ()> = Axiom::object_property_assertion(
        ObjectPropertyExpression::inverse_of(iri("urn:knows")),
        Individual::named(iri("urn:Bob")),
        Individual::anonymous(()),
    );
    let anonymous_source: Axiom<Literal, ()> = Axiom::object_property_assertion(
        ObjectPropertyExpression::named(iri("urn:knows")),
        Individual::anonymous(()),
        Individual::named(iri("urn:Bob")),
    );
    let complex: Axiom = Axiom::class_assertion(
        ClassExpression::object_complement_of(ClassExpression::named(iri("urn:Doctor"))),
        Individual::named(iri("urn:Alice")),
    );
    for axiom in [anonymous_type, anonymous_target, anonymous_source] {
        assert_eq!(
            map_named_axiom(&axiom, ()).unwrap_err(),
            MapError::AnonymousIndividual { kind: axiom.kind() }
        );
    }
    assert_eq!(
        map_named_axiom(&complex, ()).unwrap_err(),
        MapError::ComplexAssertionClass {
            kind: ClassExpressionKind::ObjectComplementOf
        }
    );
}

#[test]
fn refuses_annotated_assertions_instead_of_losing_annotations() {
    let axioms: [Axiom; 2] = [
        Axiom::class_assertion(
            ClassExpression::named(iri("urn:Doctor")),
            Individual::named(iri("urn:Alice")),
        ),
        Axiom::object_property_assertion(
            ObjectPropertyExpression::named(iri("urn:knows")),
            Individual::named(iri("urn:Alice")),
            Individual::named(iri("urn:Bob")),
        ),
    ];
    for axiom in axioms {
        let kind = axiom.kind();
        let annotated = axiom.with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("http://www.w3.org/2000/01/rdf-schema#comment"),
            AnnotationValue::Literal(Literal::string("required source annotation")),
        )]));
        assert_eq!(
            map_named_axiom(&annotated, ()).unwrap_err(),
            MapError::Annotations { kind }
        );
    }
}

#[test]
fn maps_each_named_object_property_characteristic_to_its_owl_type() {
    // OWL 2 Mapping to RDF Graphs, Second Edition, Table 1.
    type Characteristic = fn(ObjectPropertyExpression) -> Axiom;
    let cases: [(Characteristic, &str); 7] = [
        (Axiom::functional_object_property, "FunctionalProperty"),
        (
            Axiom::inverse_functional_object_property,
            "InverseFunctionalProperty",
        ),
        (Axiom::reflexive_object_property, "ReflexiveProperty"),
        (Axiom::irreflexive_object_property, "IrreflexiveProperty"),
        (Axiom::symmetric_object_property, "SymmetricProperty"),
        (Axiom::asymmetric_object_property, "AsymmetricProperty"),
        (Axiom::transitive_object_property, "TransitiveProperty"),
    ];
    for (constructor, class) in cases {
        let axiom = constructor(ObjectPropertyExpression::named(iri("urn:edge")));
        let mapped = map_named_axiom(&axiom, axiom.kind()).unwrap();
        assert_eq!(mapped.origin, axiom.kind());
        assert_eq!(
            mapped.triple,
            named_triple(
                "urn:edge",
                "http://www.w3.org/1999/02/22-rdf-syntax-ns#type",
                &format!("http://www.w3.org/2002/07/owl#{class}"),
            )
        );
    }
}

#[test]
fn functional_data_and_object_characteristics_use_the_same_rdf_type() {
    let object: Axiom =
        Axiom::functional_object_property(ObjectPropertyExpression::named(iri("urn:property")));
    let data: Axiom = Axiom::functional_data_property(iri("urn:property"));
    let object = map_named_axiom(&object, "object").unwrap();
    let data = map_named_axiom(&data, "data").unwrap();
    assert_eq!(object.triple, data.triple);
    assert_eq!(object.origin, "object");
    assert_eq!(data.origin, "data");
}

#[test]
fn refuses_annotations_and_inverse_characteristic_operands() {
    let annotated: Axiom =
        Axiom::symmetric_object_property(ObjectPropertyExpression::named(iri("urn:edge")))
            .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
                iri("urn:note"),
                AnnotationValue::Literal(Literal::string("retain provenance")),
            )]));
    assert_eq!(
        map_named_axiom(&annotated, ()).unwrap_err(),
        MapError::Annotations {
            kind: AxiomKind::SymmetricObjectProperty
        }
    );

    let inverse: Axiom =
        Axiom::functional_object_property(ObjectPropertyExpression::inverse_of(iri("urn:edge")));
    assert_eq!(
        map_named_axiom(&inverse, ()).unwrap_err(),
        MapError::AxiomFamily {
            kind: AxiomKind::FunctionalObjectProperty
        }
    );
}
