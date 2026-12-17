//! Mapping §3.1.2 Table 4: an ontology that another ontology names through
//! an ontology property (`u w x . u rdf:type owl:Ontology . w rdf:type
//! owl:OntologyProperty`) is not an ontology header, and Table 5 removes its
//! `rdf:type owl:Ontology` triple. `owl:imports`, `owl:priorVersion`,
//! `owl:backwardCompatibleWith` and `owl:incompatibleWith` are ontology
//! properties of the OWL vocabulary itself.
use owl_rdf_mapping::{DocumentItem, HeaderItem};

use crate::document::Fixture;

/// WebOnt miscellaneous-001 (wine): `owl:priorVersion` names an ontology
/// typed `owl:Ontology`; a declared ontology property names another.
#[test]
fn referenced_ontologies_are_not_headers() {
    let entries = Fixture::new("table4-referenced-ontology.rdf").entries();
    let refused: Vec<_> = entries
        .iter()
        .filter(|(_, outcome)| outcome.is_err())
        .collect();
    assert!(refused.is_empty(), "{refused:#?}");
    let ontologies = entries
        .iter()
        .filter(|(_, outcome)| matches!(outcome, Ok(DocumentItem::Ontology(_))))
        .count();
    assert_eq!(ontologies, 1, "{entries:#?}");
    let annotations = entries
        .iter()
        .filter(|(_, outcome)| {
            matches!(outcome, Ok(DocumentItem::Header(HeaderItem::Annotation(_))))
        })
        .count();
    assert_eq!(annotations, 2, "{entries:#?}");
}
