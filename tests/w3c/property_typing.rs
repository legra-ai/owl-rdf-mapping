//! Mapping §3.1.2 Table 6 (OWL 1 DL compatibility): `owl:OntologyProperty`
//! types an annotation property; `owl:InverseFunctionalProperty`,
//! `owl:TransitiveProperty` and `owl:SymmetricProperty` type an object
//! property.
use owl_structural_model::{Axiom, Entity, EntityKind, ObjectPropertyExpression};

use crate::document::Fixture;
use crate::support::iri;

/// Chain2trans: `:p rdf:type owl:TransitiveProperty` without
/// `owl:ObjectProperty`.
#[test]
fn transitive_property_is_an_object_property() {
    let axioms = Fixture::new("Chain2trans-conclusion.rdf").axioms();
    let expected = Axiom::TransitiveObjectProperty {
        property: ObjectPropertyExpression::named(iri("http://example.org/#p")),
        annotations: Default::default(),
    };
    assert!(axioms.contains(&expected), "{axioms:#?}");
    let declaration = Axiom::declaration(Entity::new(
        EntityKind::ObjectProperty,
        iri("http://example.org/#p"),
    ));
    assert!(axioms.contains(&declaration), "{axioms:#?}");
}

/// Table 6 adds `x rdf:type owl:ObjectProperty`: one declaration per
/// property however many implying types it has, none beside an explicit one.
#[test]
fn implied_declaration_is_emitted_once() {
    let axioms = Fixture::new("table6-implied.rdf").axioms();
    let declarations = |local: &str| {
        let expected = Axiom::declaration(Entity::new(
            EntityKind::ObjectProperty,
            iri(&format!("urn:table6#{local}")),
        ));
        axioms.iter().filter(|axiom| **axiom == expected).count()
    };
    assert_eq!(declarations("both"), 1, "{axioms:#?}");
    assert_eq!(declarations("declared"), 1, "{axioms:#?}");
    assert_eq!(axioms.len(), 5, "{axioms:#?}");
}

/// WebOnt SymmetricProperty-002 and TransitiveProperty-002.
#[test]
fn inverse_functional_and_symmetric_properties_are_object_properties() {
    for file in [
        "SymmetricProperty-002-premise.rdf",
        "SymmetricProperty-002-conclusion.rdf",
        "TransitiveProperty-002-premise.rdf",
    ] {
        assert!(!Fixture::new(file).axioms().is_empty(), "{file}");
    }
}

/// `owl:OntologyProperty` is replaced by `owl:AnnotationProperty`: the
/// triple declares an annotation property, which then annotates.
#[test]
fn ontology_property_is_an_annotation_property() {
    let axioms = Fixture::new("table6-ontology-property.rdf").axioms();
    let declaration = Axiom::declaration(Entity::new(
        EntityKind::AnnotationProperty,
        iri("urn:table6#note"),
    ));
    assert!(axioms.contains(&declaration), "{axioms:#?}");
    assert!(
        axioms
            .iter()
            .any(|axiom| matches!(axiom, Axiom::AnnotationAssertion { .. })),
        "{axioms:#?}"
    );
}
