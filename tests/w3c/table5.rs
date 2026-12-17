//! Mapping §3.1.2 Table 5: triples redundant in OWL 1 DL documents are
//! removed before parsing (`rdfs:Class` beside `owl:Class`,
//! `owl:Restriction`, ...; `owl:Class` beside `owl:Restriction`;
//! `rdf:Property` beside a property type; `rdf:List` on a list cell).
use owl_structural_model::Axiom;

use crate::document::Fixture;

/// WebOnt TransitiveProperty-002 conclusion: a restriction also typed
/// `owl:Class`.
#[test]
fn restriction_typed_as_class() {
    let axioms = Fixture::new("TransitiveProperty-002-conclusion.rdf").axioms();
    assert!(
        axioms
            .iter()
            .any(|axiom| matches!(axiom, Axiom::ClassAssertion { .. })),
        "{axioms:#?}"
    );
}

/// Redundant `rdfs:Class` and `rdf:Property` types on named entities and
/// blank restrictions map to nothing; everything else still maps.
#[test]
fn redundant_types_are_dropped() {
    let axioms = Fixture::new("table5.rdf").axioms();
    assert_eq!(axioms.len(), 4, "{axioms:#?}");
}
