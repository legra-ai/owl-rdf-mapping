//! Mapping §3: a graph is OWL 2 DL only when the reverse mapping consumes
//! every triple. An index-backed read marks what it consumes and reports
//! each leftover triple.
use std::sync::Arc;

use owl_rdf_mapping::index::{
    GovernedQuadIndexWriter, GraphScope, QuadIndexWriter, ResidencyLimit, RunDestination,
};
use owl_rdf_mapping::{DocumentItem, MappingError};
use rdf_structural_model::{GraphName, Quad, Subject, Triple};
use sort_governor::{MemoryPressure, SortSpec, SorterConfig, SorterHandle, StaticPressure};

use crate::document::Fixture;

/// The conclusion of WebOnt I5.26-010 without the restriction's
/// `owl:onProperty` triple: no pattern of Mapping Table 13 matches the
/// node, so its two remaining triples are left over.
fn restriction_without_property() -> Vec<Triple> {
    Fixture::new("I5.26-010-conclusion.rdf")
        .triples()
        .into_iter()
        .filter(|triple| !triple.predicate().as_str().ends_with("#onProperty"))
        .collect()
}

/// WebOnt I5.26-010, labelled OWL 2 DL: the conclusion's restriction is
/// used by no axiom. Mapping §3.2.4 Table 13 matches `_:x rdf:type
/// owl:Restriction . _:x owl:minCardinality NN_INT(n) . _:x owl:onProperty
/// y . { OPE(y) ≠ ε }` whether or not another triple refers to `_:x`, and
/// "each time a pattern is matched, the matched triples are removed from
/// G". Nothing is left over, and the ontology is the declaration alone.
#[test]
fn unused_restriction_is_translated() {
    let fixture = Fixture::new("I5.26-010-conclusion.rdf");
    assert_eq!(fixture.leftovers(), Vec::new());
    let entries = fixture.indexed_entries();
    assert!(entries.iter().all(|(_, outcome)| outcome.is_ok()));
    let axioms = entries
        .iter()
        .filter(|(_, outcome)| matches!(outcome, Ok(DocumentItem::Axiom(_))))
        .count();
    assert_eq!(axioms, 1, "the declaration of the property");
}

/// A restriction no pattern matches is left over with every triple of it.
#[test]
fn unmatched_restriction_is_left_over() {
    let leftovers = Fixture::unconsumed(Fixture::index_and_read(restriction_without_property()));
    let predicates: Vec<&str> = leftovers
        .iter()
        .map(|triple| triple.predicate().as_str())
        .collect();
    assert_eq!(leftovers.len(), 2, "{leftovers:?}");
    for local in ["#type", "#minCardinality"] {
        assert!(
            predicates
                .iter()
                .any(|predicate| predicate.ends_with(local)),
            "{local} not left over: {predicates:?}"
        );
    }
    assert!(
        leftovers
            .iter()
            .all(|triple| matches!(triple.subject(), Subject::BlankNode(_)))
    );
}

/// The leftover entries come after every item, each refused as unconsumed.
#[test]
fn leftovers_follow_the_items() {
    let entries = Fixture::index_and_read(restriction_without_property());
    let first = entries
        .iter()
        .position(|(_, outcome)| matches!(outcome, Err(MappingError::Unconsumed)))
        .expect("leftovers reported");
    assert!(
        entries[first..]
            .iter()
            .all(|(_, outcome)| matches!(outcome, Err(MappingError::Unconsumed)))
    );
}

/// Every other fixture whose items all map leaves no triple over.
#[test]
fn mapped_documents_leave_nothing_over() {
    let mut checked = 0;
    for file in Fixture::all() {
        let fixture = Fixture::new(file);
        if fixture
            .entries()
            .iter()
            .any(|(_, outcome)| outcome.is_err())
        {
            continue;
        }
        assert_eq!(fixture.leftovers(), Vec::new(), "{file}");
        checked += 1;
    }
    assert!(checked > 10, "only {checked} fixtures checked");
}

/// A disk-resident index spills its marks beside the run file and reads
/// each leftover back by ordinal; it reports what the in-memory index does.
#[tokio::test(flavor = "multi_thread")]
async fn disk_resident_index_reports_the_same_leftovers() {
    let triples = restriction_without_property();
    let pressure: Arc<dyn MemoryPressure> = Arc::new(StaticPressure::new(1 << 30, 0));
    let directory = tempfile::tempdir().expect("tempdir");
    let sorter = SorterHandle::spawn(
        SorterConfig::from_fd_limit(256),
        160,
        pressure,
        directory.path().to_path_buf(),
    );
    let mut writer = GovernedQuadIndexWriter::new(
        &sorter,
        SortSpec::new(triples.len() as u64, 0),
        GraphScope::Union,
        RunDestination::new(directory.path().join("disk.run"), ResidencyLimit::DISK),
    )
    .await
    .expect("admitted");
    for triple in triples.clone() {
        writer
            .insert(Quad::new(triple, GraphName::Default))
            .await
            .expect("insert");
    }
    let index = writer.seal().await.expect("seal");
    assert!(index.disk_path().is_some());
    let mut disk = Fixture::unconsumed(Fixture::read_indexed(&index).await);
    let mut memory = Fixture::unconsumed(Fixture::index_and_read(triples));
    disk.sort_by_key(|triple| format!("{triple:?}"));
    memory.sort_by_key(|triple| format!("{triple:?}"));
    assert_eq!(disk.len(), 2);
    assert_eq!(disk, memory);
}
