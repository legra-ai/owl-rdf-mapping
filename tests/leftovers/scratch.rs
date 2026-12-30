//! What a tracked read leaves on disk while it runs and when it is over.
use std::path::{Path, PathBuf};

use owl_rdf_mapping::leftover::{LeftoverBudget, LeftoverSpill, TrackedReadError};
use owl_rdf_mapping::{
    CancellationToken, ConsumptionRead, DocumentDeclarations, DocumentReader, Limits, ReadError,
    TrackedGraph, TripleCursor,
};
use rdf_structural_model::{Literal, Term, Triple};
use sort_governor::SorterError;

use crate::graphs;
use crate::routes::spill;
use crate::support::{Graph, RDFS, triple};

/// Restriction fragments left over, with 1.2 MiB of comments: the log has
/// several pieces.
fn left_over() -> Vec<Triple> {
    let mut triples = graphs::header();
    for at in 0..300 {
        let label = format!("r{at}");
        triples.extend(graphs::restriction_fragment(&label));
        triples.push(triple(
            graphs::blank(&label),
            RDFS,
            "comment",
            Term::Literal(Literal::string(format!("{at} {}", "x".repeat(4096)))),
        ));
    }
    triples
}

/// The log of the read spilling to `scratch`, when it has a file.
fn log_file(scratch: &Path) -> Option<PathBuf> {
    std::fs::read_dir(scratch)
        .expect("scratch")
        .map(|entry| entry.expect("entry").path())
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("replay-"))
        })
        .map(|directory| directory.join("rows.rows"))
}

fn is_empty(scratch: &Path) -> bool {
    let mut entries = std::fs::read_dir(scratch).expect("scratch");
    entries.next().is_none()
}

fn tracked(triples: Vec<Triple>, spill: &LeftoverSpill) -> TrackedGraph<Graph<'static>> {
    // One row at a time: the log is read again for each.
    let budget = LeftoverBudget::new(std::num::NonZeroUsize::new(8192).expect("nonzero"));
    TrackedGraph::new(Graph::new(triples), spill, budget)
}

/// Read `graph` to its end, calling `at_refusal` at each left-over triple;
/// how many there were.
async fn read(
    graph: &TrackedGraph<Graph<'static>>,
    mut at_refusal: impl FnMut(usize),
) -> Result<usize, TrackedReadError<std::convert::Infallible>> {
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let mut reader = DocumentReader::new(graph, &DocumentDeclarations, &limits, &cancellation);
    let mut refusals = 0;
    loop {
        match reader.next().await {
            Ok(Some(entry)) if entry.outcome().is_err() => {
                refusals += 1;
                at_refusal(refusals);
            }
            Ok(Some(_)) => {}
            Ok(None) => return Ok(refusals),
            Err(ReadError::Access(error)) => return Err(error),
            Err(error) => panic!("{error:?}"),
        }
    }
}

/// `close` removes every file of the read before it returns.
#[tokio::test(flavor = "multi_thread")]
async fn closing_leaves_nothing_on_disk() {
    let scratch = tempfile::tempdir().expect("tempdir");
    let graph = tracked(left_over(), &spill(scratch.path(), 64 << 20));
    let mut seen = false;
    let refusals = read(&graph, |_| seen |= log_file(scratch.path()).is_some());
    assert_eq!(refusals.await.expect("read"), 900);
    assert!(seen, "the read had a log on disk");
    graph.close().await.expect("close");
    assert!(is_empty(scratch.path()));
}

/// A read closed half-way leaves nothing either.
#[tokio::test(flavor = "multi_thread")]
async fn closing_an_unfinished_read_leaves_nothing_on_disk() {
    let scratch = tempfile::tempdir().expect("tempdir");
    let graph = tracked(left_over(), &spill(scratch.path(), 64 << 20));
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
    loop {
        let entry = reader.next().await.expect("read").expect("entry");
        if entry.outcome().is_err() {
            break;
        }
    }
    drop(reader);
    assert!(log_file(scratch.path()).is_some());
    graph.close().await.expect("close");
    assert!(is_empty(scratch.path()));
}

/// `close` removes all it can: when the files of the sorts stay, because
/// their directory is read-only, it says so and still removes the log.
/// On one thread, the task that a drop starts cannot do it unseen.
#[cfg(unix)]
#[tokio::test]
async fn closing_goes_on_after_a_file_that_stays() {
    use std::os::unix::fs::PermissionsExt;
    let allow = |directory: &Path, mode| {
        std::fs::set_permissions(directory, std::fs::Permissions::from_mode(mode)).expect("mode");
    };
    let (sorts, log) = (
        tempfile::tempdir().expect("tempdir"),
        tempfile::tempdir().expect("tempdir"),
    );
    let sorter = spill(sorts.path(), 1 << 20).sorter().clone();
    let mut triples = graphs::header();
    for at in 0..10_000 {
        let comment = Term::Literal(Literal::string(format!("{at} {}", "x".repeat(100))));
        triples.push(triple(
            triples[0].subject().clone(),
            RDFS,
            "comment",
            comment,
        ));
    }
    let graph = tracked(triples, &LeftoverSpill::new(sorter, log.path()));
    let mut scan = graph.scan(65536).await.expect("scan");
    while scan.next().await.expect("row").is_some() {}
    drop(scan);
    assert!(!is_empty(sorts.path()) && !is_empty(log.path()));
    allow(sorts.path(), 0o500);
    let closed = graph.close().await;
    allow(sorts.path(), 0o700);
    assert!(
        matches!(closed, Err(TrackedReadError::Sort(SorterError::Io(_)))),
        "{closed:?}"
    );
    assert!(is_empty(log.path()), "the log is still there");
}

/// A document that maps completely has no use for its log once the last
/// triple is judged: it is gone when the read ends, before `close`.
#[tokio::test(flavor = "multi_thread")]
async fn a_complete_mapping_leaves_nothing_on_disk() {
    let scratch = tempfile::tempdir().expect("tempdir");
    let mut triples = graphs::header();
    for at in 0..300 {
        triples.push(triple(
            graphs::header()[0].subject().clone(),
            RDFS,
            "comment",
            Term::Literal(Literal::string(format!("{at} {}", "x".repeat(4096)))),
        ));
    }
    let graph = tracked(triples, &spill(scratch.path(), 64 << 20));
    assert_eq!(read(&graph, |_| {}).await.expect("read"), 0);
    assert!(is_empty(scratch.path()));
    assert_eq!(graph.stats().await.leftovers, 0);
}

/// The document reader reports a log that was changed under it; it does
/// not leave the rows out.
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_log_ends_the_read_with_an_error() {
    let scratch = tempfile::tempdir().expect("tempdir");
    let graph = tracked(left_over(), &spill(scratch.path(), 64 << 20));
    let read = read(&graph, |refusals| {
        if refusals == 1 {
            let path = log_file(scratch.path()).expect("log");
            let mut bytes = std::fs::read(&path).expect("file");
            let middle = bytes.len() / 2;
            bytes[middle] ^= 1;
            std::fs::write(&path, bytes).expect("change");
        }
    });
    let error = read.await.expect_err("a changed log");
    assert!(
        matches!(error, TrackedReadError::Sort(SorterError::FileChanged(_))),
        "{error:?}"
    );
}
