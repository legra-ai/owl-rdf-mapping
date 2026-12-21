//! The memory bound of left-over detection, and its typed refusals.
use std::num::NonZeroUsize;

use owl_rdf_mapping::ReadError;
use owl_rdf_mapping::leftover::{LeftoverBudget, TrackedReadError};
use rdf_structural_model::{Literal, Term, Triple};

use crate::graphs;
use crate::routes::{Tracked, indexed};
use crate::support::{RDFS, triple};

/// A header and `count` restriction fragments: two left-over triples each.
fn many_orphans(count: usize) -> Vec<Triple> {
    let mut triples = graphs::header();
    for at in 0..count {
        triples.extend(graphs::restriction_fragment(&format!("r{at}")));
    }
    triples
}

/// 4,000 left-over rows are read through a window of 2 KiB: the window
/// never holds more than its budget, and nothing is lost or repeated.
#[tokio::test(flavor = "multi_thread")]
async fn the_window_stays_within_its_budget() {
    let budget = LeftoverBudget::new(NonZeroUsize::new(2048).unwrap());
    let read = Tracked::read_within(many_orphans(2000), 64 << 20, budget)
        .await
        .expect("read");
    assert_eq!(read.leftovers.len(), 4000);
    assert_eq!(read.stats.leftovers, 4000);
    assert!(read.stats.peak_window_bytes <= budget.window_bytes());
    assert!(
        read.stats.windows > 1000,
        "{} windows: the rows were not windowed",
        read.stats.windows
    );
    let mut distinct = read.leftovers.clone();
    distinct.sort_by_key(|triple| format!("{triple:?}"));
    distinct.dedup();
    assert_eq!(distinct.len(), 4000);
}

/// The sorts spill instead of growing: 9,000 left-over triples carrying
/// 12 MiB of literals are tracked under a governor allowed 8 MiB. The
/// governor never reserves more than its ceiling, so the triples cannot all
/// have been in memory, and the report still equals the index route's.
#[tokio::test(flavor = "multi_thread")]
async fn the_sorts_stay_within_the_governor() {
    const CEILING: u64 = 8 << 20;
    let mut triples = graphs::header();
    let mut content = 0;
    for at in 0..3000 {
        let label = format!("r{at}");
        let comment = format!("{at} {}", "x".repeat(4096));
        content += comment.len() as u64;
        triples.extend(graphs::restriction_fragment(&label));
        triples.push(triple(
            graphs::blank(&label),
            RDFS,
            "comment",
            Term::Literal(Literal::string(comment)),
        ));
    }
    assert!(content > CEILING);
    let scratch = tempfile::tempdir().expect("tempdir");
    let sorter = crate::routes::sorter(scratch.path(), CEILING);
    let read = Tracked::read_with(triples.clone(), sorter.clone(), LeftoverBudget::DEFAULT)
        .await
        .expect("read");
    let stats = sorter.stats().await.expect("governor");
    assert!(stats.memory_bytes_limit <= CEILING, "{stats:?}");
    assert!(stats.memory_bytes_peak <= CEILING, "{stats:?}");
    assert_eq!(read.stats.scanned, triples.len() as u64);
    assert_eq!(read.leftovers.len(), 9000);
    read.reported
        .assert_same(&indexed(triples).await, "governed");
}

/// A row larger than the whole window is refused by name, not held.
#[tokio::test(flavor = "multi_thread")]
async fn a_row_over_the_window_budget_is_a_typed_refusal() {
    let budget = LeftoverBudget::new(NonZeroUsize::new(64).unwrap());
    let outcome = Tracked::read_within(many_orphans(1), 64 << 20, budget).await;
    assert!(matches!(
        outcome,
        Err(ReadError::Access(TrackedReadError::WindowBudget { budget: 64, needed })) if needed > 64
    ));
}

/// A governor without room for one row refuses with its typed budget
/// error; the read does not continue without marks.
#[tokio::test(flavor = "multi_thread")]
async fn a_governor_without_room_is_a_typed_refusal() {
    let outcome = Tracked::read_within(many_orphans(1), 64, LeftoverBudget::DEFAULT).await;
    assert!(
        matches!(
            outcome,
            Err(ReadError::Access(TrackedReadError::Sort(
                sort_governor::SorterError::MemoryBudget { .. }
            )))
        ),
        "{:?}",
        outcome.err()
    );
}

/// Complete restrictions no axiom uses are translated after the scan, and
/// their marks reach rows that wait in later windows: 400 outer
/// restrictions each consume the inner one scanned 800 rows after them.
/// The marks outgrow one batch, so they are replayed from their log.
#[tokio::test(flavor = "multi_thread")]
async fn late_marks_reach_rows_in_later_windows() {
    let mut triples = graphs::header();
    let inner = |at: usize| format!("inner{at}");
    for at in 0..400 {
        let filler = crate::support::term(&graphs::blank(&inner(at)));
        triples.extend(graphs::some_values_from(&format!("outer{at}"), filler));
    }
    for at in 0..400 {
        triples.extend(graphs::some_values_from(&inner(at), graphs::named("A")));
    }
    triples.extend(graphs::restriction_fragment("orphan"));
    let budget = LeftoverBudget::new(NonZeroUsize::new(2048).unwrap());
    let read = Tracked::read_within(triples.clone(), 64 << 20, budget)
        .await
        .expect("read");
    assert_eq!(read.stats.leftovers, 2402, "unmarked when the scan ended");
    assert_eq!(read.leftovers.len(), 2, "only the fragment stays left over");
    // Each outer translation marks its three rows and the inner's three,
    // and the rows its typing probes read.
    assert!(read.stats.late_marks >= 400 * 6, "{:?}", read.stats);
    assert!(read.stats.peak_window_bytes <= budget.window_bytes());
    read.reported
        .assert_same(&indexed(triples).await, "late marks");
}
