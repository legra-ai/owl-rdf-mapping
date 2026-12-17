//! Mapping §3: a graph is OWL 2 DL only when the reverse mapping consumes
//! every triple. An index-backed read marks what it consumes and reports
//! each leftover triple.
use std::sync::Arc;

use owl_rdf_mapping::MappingError;
use owl_rdf_mapping::index::{
    GovernedQuadIndexWriter, GraphScope, QuadIndexWriter, ResidencyLimit, RunDestination,
};
use rdf_structural_model::Subject;
use rdf_structural_model::{GraphName, Quad};
use sort_governor::{MemoryPressure, SortSpec, SorterConfig, SorterHandle, StaticPressure};

use crate::document::Fixture;

/// WebOnt I5.26-010: the conclusion's restriction is used by no axiom, so
/// its three triples are left over and the graph is not OWL 2 DL.
#[test]
fn unused_restriction_is_left_over() {
    let fixture = Fixture::new("I5.26-010-conclusion.rdf");
    let leftovers = fixture.leftovers();
    let predicates: Vec<&str> = leftovers
        .iter()
        .map(|triple| triple.predicate().as_str())
        .collect();
    assert_eq!(leftovers.len(), 3, "{leftovers:?}");
    for local in ["#type", "#onProperty", "#minCardinality"] {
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
    let entries = Fixture::new("I5.26-010-conclusion.rdf").indexed_entries();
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
        if file == "I5.26-010-conclusion.rdf" {
            continue;
        }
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
    let fixture = Fixture::new("I5.26-010-conclusion.rdf");
    let triples = fixture.triples();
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
    for triple in triples {
        writer
            .insert(Quad::new(triple, GraphName::Default))
            .await
            .expect("insert");
    }
    let index = writer.seal().await.expect("seal");
    assert!(index.disk_path().is_some());
    let mut disk = Fixture::unconsumed(Fixture::read_indexed(&index).await);
    let mut memory = fixture.leftovers();
    disk.sort_by_key(|triple| format!("{triple:?}"));
    memory.sort_by_key(|triple| format!("{triple:?}"));
    assert_eq!(disk.len(), 3);
    assert_eq!(disk, memory);
}
