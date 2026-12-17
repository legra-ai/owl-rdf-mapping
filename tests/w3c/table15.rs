//! Mapping §3.2.4 Table 15: OWL 1 DL class constructors on a blank node
//! with an empty or one-element list.
use owl_structural_model::{Axiom, ClassExpression};

use crate::document::Fixture;
use crate::support::iri;

const I5_26_001: &str = "http://www.w3.org/2002/03owlt/I5.26/consistent001#";

/// WebOnt I5.26-001: `_:B owl:intersectionOf (:B)` is `CE(:B)`, so
/// `[] rdf:type _:B` is a class assertion of `:B`.
#[test]
fn single_operand_intersection_is_its_operand() {
    let axioms = Fixture::new("I5.26-001-premise.rdf").axioms();
    let class = ClassExpression::named(iri(&format!("{I5_26_001}B")));
    assert!(
        axioms.iter().any(|axiom| matches!(axiom,
            Axiom::ClassAssertion { class: asserted, .. } if *asserted == class)),
        "{axioms:#?}"
    );
}

/// WebOnt cardinality-004: a one-restriction `owl:intersectionOf` is that
/// restriction.
#[test]
fn single_operand_intersection_in_superclass() {
    let axioms = Fixture::new("cardinality-004-conclusion.rdf").axioms();
    assert!(
        axioms.iter().any(|axiom| matches!(
            axiom,
            Axiom::SubClassOf {
                super_class: ClassExpression::ObjectExactCardinality { .. },
                ..
            }
        )),
        "{axioms:#?}"
    );
    assert!(
        !Fixture::new("cardinality-004-premise.rdf")
            .axioms()
            .is_empty()
    );
}

/// Table 15: `owl:unionOf ()` is `owl:Nothing`, `owl:intersectionOf ()` is
/// `owl:Thing`, `owl:oneOf ()` is `owl:Nothing`.
#[test]
fn empty_constructors_are_top_and_bottom() {
    let axioms = Fixture::new("table15-empty.rdf").axioms();
    let thing = ClassExpression::named(iri("http://www.w3.org/2002/07/owl#Thing"));
    let nothing = ClassExpression::named(iri("http://www.w3.org/2002/07/owl#Nothing"));
    let supers: Vec<_> = axioms
        .iter()
        .filter_map(|axiom| match axiom {
            Axiom::SubClassOf { super_class, .. } => Some(super_class.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        supers.iter().filter(|c| **c == thing).count(),
        1,
        "{axioms:#?}"
    );
    assert_eq!(
        supers.iter().filter(|c| **c == nothing).count(),
        2,
        "{axioms:#?}"
    );
}
