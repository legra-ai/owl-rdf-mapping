//! Mapping §3.2.4 Table 14: OWL 1 DL `owl:DataRange` enumerations.
use owl_structural_model::{Axiom, DataRange};

use crate::document::Fixture;
use crate::support::{RDFS, vocab};

fn ranges(file: &'static str) -> Vec<DataRange> {
    Fixture::new(file)
        .axioms()
        .into_iter()
        .filter_map(|axiom| match axiom {
            Axiom::DataPropertyRange { range, .. } => Some(range.into_data_range()),
            _ => None,
        })
        .collect()
}

/// WebOnt oneOf-004: two `owl:DataRange` literal enumerations as ranges.
#[test]
fn data_range_enumeration_is_data_one_of() {
    let ranges = ranges("oneOf-004-premise.rdf");
    assert_eq!(ranges.len(), 2, "{ranges:#?}");
    assert!(
        ranges
            .iter()
            .all(|range| matches!(range, DataRange::DataOneOf { .. })),
        "{ranges:#?}"
    );
}

/// `owl:oneOf ()` on an `owl:DataRange` is `DataComplementOf(rdfs:Literal)`.
#[test]
fn empty_data_range_enumeration_is_empty() {
    assert_eq!(
        ranges("table14-empty.rdf"),
        vec![DataRange::data_complement_of(DataRange::datatype(vocab(
            RDFS, "Literal"
        )))]
    );
}
