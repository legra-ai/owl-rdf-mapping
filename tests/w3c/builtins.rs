//! Structural Specification §5.8 Table 5: declarations of the built-in
//! entities are implicitly present in every OWL 2 ontology.
use crate::document::Fixture;

/// `owl:topObjectProperty` in an existential restriction.
#[test]
fn top_object_property_is_declared() {
    assert!(
        !Fixture::new("TopObjectProperty-001-premise.rdf")
            .axioms()
            .is_empty()
    );
}

/// `owl:bottomObjectProperty` in an existential restriction.
#[test]
fn bottom_object_property_is_declared() {
    assert!(
        !Fixture::new("BottomObjectProperty-001-premise.rdf")
            .axioms()
            .is_empty()
    );
}

/// `owl:bottomDataProperty` in a data restriction.
#[test]
fn bottom_data_property_is_declared() {
    assert!(
        !Fixture::new("BottomDataProperty-001-premise.rdf")
            .axioms()
            .is_empty()
    );
}
