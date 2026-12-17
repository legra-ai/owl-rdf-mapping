//! Mapping §3.2.5 Table 18: OWL 1 DL class constructors whose subject is a
//! declared named class are class equivalences.
use owl_rdf_mapping::MappingError;
use owl_structural_model::{Axiom, ClassExpression, Individual};
use rdf_structural_model::Term;

use crate::document::Fixture;
use crate::support::{OWL, iri, vocab};

fn named(value: &str) -> ClassExpression {
    ClassExpression::named(iri(value))
}

fn equivalent(left: ClassExpression, right: ClassExpression) -> Axiom {
    Axiom::equivalent_classes(vec![left, right]).unwrap()
}

/// WebOnt I5.2-005: `:notAorB owl:intersectionOf (:notA :notB)`.
#[test]
fn named_intersection_is_an_equivalence() {
    let base = "http://www.w3.org/2002/03owlt/I5.2/consistent005#";
    let axioms = Fixture::new("I5.2-005-premise.rdf").axioms();
    let expected = equivalent(
        named(&format!("{base}notAorB")),
        ClassExpression::object_intersection_of(vec![
            named(&format!("{base}notA")),
            named(&format!("{base}notB")),
        ])
        .unwrap(),
    );
    assert!(axioms.contains(&expected), "{axioms:#?}");
}

/// Every row of Table 18 on a declared class.
#[test]
fn every_table_row_maps() {
    let axioms = Fixture::new("table18.rdf").axioms();
    let class = |local: &str| named(&format!("urn:table18#{local}"));
    let thing = ClassExpression::named(vocab(OWL, "Thing"));
    let nothing = ClassExpression::named(vocab(OWL, "Nothing"));
    let pair = ClassExpression::object_one_of(vec![
        Individual::Named(iri("urn:table18#a")),
        Individual::Named(iri("urn:table18#b")),
    ])
    .unwrap();
    for expected in [
        equivalent(class("Top"), thing),
        equivalent(class("Bottom"), nothing.clone()),
        equivalent(class("None"), nothing),
        equivalent(class("Same"), class("Other")),
        equivalent(
            class("Not"),
            ClassExpression::object_complement_of(class("Other")),
        ),
        equivalent(class("Pair"), pair),
    ] {
        assert!(axioms.contains(&expected), "{expected:?} in {axioms:#?}");
    }
}

/// `CE(*:x) ≠ ε` is a precondition: an undeclared subject is refused with
/// a precise error, not as a property assertion.
#[test]
fn undeclared_subject_is_refused_precisely() {
    let fixture = Fixture::new("table18.rdf");
    let mut triples = fixture.triples();
    triples.retain(|triple| {
        !(triple.subject() == &rdf_structural_model::Subject::Iri(iri("urn:table18#Not"))
            && triple.object() == &Term::Iri(vocab(OWL, "Class")))
    });
    let refused: Vec<_> = Fixture::read(triples)
        .into_iter()
        .filter_map(|(_, outcome)| outcome.err())
        .collect();
    assert_eq!(
        refused,
        vec![MappingError::Malformed(
            "OWL 1 class constructor requires an owl:Class declaration of its subject"
        )]
    );
}
