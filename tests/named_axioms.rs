use iri_rfc3987::Iri;
use owl_rdf_mapping::{MapError, map_named_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, AxiomKind, ClassExpression,
    ClassExpressionKind, Entity, EntityKind,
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
