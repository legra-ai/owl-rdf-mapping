//! Mapping §3.2.5 Table 16: `rdfs:subClassOf`, `owl:equivalentClass` and
//! `owl:disjointWith` relate class expressions `x` and `y`, blank or named.
//! A blank class expression that is also the subject of such an axiom is
//! still a class expression wherever it is used.
use owl_structural_model::{Axiom, ClassExpression};

use crate::document::Fixture;
use crate::support::iri;

fn named(base: &str, local: &str) -> ClassExpression {
    ClassExpression::named(iri(&format!("{base}#{local}")))
}

fn disjoint(left: ClassExpression, right: ClassExpression) -> Axiom {
    Axiom::disjoint_classes(vec![left, right]).unwrap()
}

/// WebOnt disjointWith-003: `_:A owl:disjointWith _:B` between blank
/// one-operand unions.
#[test]
fn blank_disjoint_with_blank() {
    let base = "http://www.w3.org/2002/03owlt/disjointWith/consistent003";
    let axioms = Fixture::new("disjointWith-003-premise.rdf").axioms();
    assert!(
        axioms.contains(&disjoint(named(base, "A"), named(base, "B"))),
        "{axioms:#?}"
    );
}

/// WebOnt disjointWith-007: `:A owl:disjointWith _:D` where `_:D` has its
/// own `owl:disjointWith` axioms.
#[test]
fn named_disjoint_with_blank_axiom_subject() {
    let base = "http://www.w3.org/2002/03owlt/disjointWith/consistent007";
    let axioms = Fixture::new("disjointWith-007-premise.rdf").axioms();
    for (left, right) in [("A", "D"), ("A", "E"), ("B", "C"), ("D", "E")] {
        let expected = disjoint(named(base, left), named(base, right));
        assert!(axioms.contains(&expected), "{expected:?} in {axioms:#?}");
    }
}

/// WebOnt equivalentClass-009: `_:a owl:equivalentClass _:b` and friends.
#[test]
fn blank_equivalent_to_blank() {
    let axioms = Fixture::new("equivalentClass-009-premise.rdf").axioms();
    let equivalences = axioms
        .iter()
        .filter(|axiom| matches!(axiom, Axiom::EquivalentClasses { .. }))
        .count();
    assert_eq!(equivalences, 3, "{axioms:#?}");
}

/// WebOnt I5.26-002 and I5.26-005: a blank class with an axiom is still
/// the type of an individual and a disjointness operand.
#[test]
fn blank_axiom_subject_used_as_class() {
    assert!(!Fixture::new("I5.26-002-premise.rdf").axioms().is_empty());
    assert!(!Fixture::new("I5.26-005-premise.rdf").axioms().is_empty());
}
