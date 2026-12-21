//! What left-over detection costs on the `RdfRead` route: the same
//! document read without it (`WithoutLeftoverDetection`) and with it
//! (`TrackedGraph`), under a roomy and under a tight sort governor.
//!
//! Run with `BENCH_LEFTOVERS=1 cargo bench --bench comparison`;
//! `BENCH_CLASSES` sizes the document (about 11 triples per class).

use std::sync::Arc;
use std::time::{Duration, Instant};

use owl_rdf_mapping::leftover::{LeftoverBudget, LeftoverSpill, LeftoverStats};
use owl_rdf_mapping::vocabulary::VocabularyTable;
use owl_rdf_mapping::{
    CancellationToken, ConsumptionRead, CoveringDeclarations, DocumentReader, Limits, TrackedGraph,
    WithoutLeftoverDetection,
};
use rdf_structural_model::Triple;
use sort_governor::{MemoryPressure, SorterConfig, SorterHandle, StaticPressure};
use tokio::runtime::Runtime;

use crate::graph::Graph;
use crate::measure::PeakAllocator;

const RUNS: usize = 3;

/// One measured way of reading the document.
struct Reading {
    name: &'static str,
    best: Duration,
    peak_bytes: usize,
    entries: usize,
    refused: usize,
    stats: Option<LeftoverStats>,
}

/// Every entry of `graph`, counted; refusals are counted, not fatal.
async fn read<G: ConsumptionRead>(graph: &G, declarations: &VocabularyTable) -> (usize, usize)
where
    G::Error: std::fmt::Debug,
{
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let declarations = CoveringDeclarations::new(declarations);
    let mut reader = DocumentReader::new(graph, &declarations, &limits, &cancellation);
    let (mut entries, mut refused) = (0, 0);
    while let Some(entry) = reader.next().await.expect("read") {
        entries += 1;
        refused += usize::from(entry.outcome().is_err());
    }
    assert!(reader.coverage().is_some());
    (entries, refused)
}

fn spill(scratch: &std::path::Path, memory_bytes: u64) -> LeftoverSpill {
    let pressure: Arc<dyn MemoryPressure> = Arc::new(StaticPressure::new(memory_bytes, 0));
    let sorter = SorterHandle::spawn(
        SorterConfig::from_fd_limit(256),
        160,
        pressure,
        scratch.to_path_buf(),
    );
    LeftoverSpill::new(sorter, scratch)
}

/// Read the document `RUNS + 1` times as `open` wraps its graph: the first
/// run measures the peak heap growth, the others the best wall time.
fn measure<G: ConsumptionRead>(
    allocator: &PeakAllocator,
    runtime: &Runtime,
    name: &'static str,
    triples: &[Triple],
    declarations: &VocabularyTable,
    open: impl Fn(Graph) -> G,
    stats: impl AsyncFn(&G) -> Option<LeftoverStats>,
) -> Reading
where
    G::Error: std::fmt::Debug,
{
    let mut reading = Reading {
        name,
        best: Duration::MAX,
        peak_bytes: 0,
        entries: 0,
        refused: 0,
        stats: None,
    };
    for run in 0..=RUNS {
        // The graph is the store: built outside the measurement.
        let graph = runtime.block_on(async { open(Graph::index(triples.iter().cloned())) });
        let base = allocator.reset_peak();
        let start = Instant::now();
        let (entries, refused) = runtime.block_on(read(&graph, declarations));
        let elapsed = start.elapsed();
        if run == 0 {
            reading.peak_bytes = allocator.peak().saturating_sub(base);
            reading.entries = entries;
            reading.refused = refused;
            reading.stats = runtime.block_on(stats(&graph));
        } else {
            reading.best = reading.best.min(elapsed);
        }
        runtime.block_on(async { drop(graph) });
    }
    reading
}

/// Print the cost of left-over detection for the document of `triples`.
pub fn report(allocator: &PeakAllocator, triples: &[Triple]) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime");
    let mut declarations = VocabularyTable::new();
    triples
        .iter()
        .for_each(|triple| declarations.observe(triple));
    let scratch = tempfile::tempdir().expect("tempdir");
    let tracked = |memory_bytes: u64| {
        let scratch = scratch.path().to_path_buf();
        move |graph: Graph| {
            TrackedGraph::new(
                graph,
                &spill(&scratch, memory_bytes),
                LeftoverBudget::DEFAULT,
            )
        }
    };
    let counters = async |graph: &TrackedGraph<Graph>| Some(graph.stats().await);
    let readings = [
        measure(
            allocator,
            &runtime,
            "without detection",
            triples,
            &declarations,
            WithoutLeftoverDetection::new,
            async |_| None,
        ),
        measure(
            allocator,
            &runtime,
            "tracked, 1 GiB governor",
            triples,
            &declarations,
            tracked(1 << 30),
            counters,
        ),
        measure(
            allocator,
            &runtime,
            "tracked, 16 MiB governor",
            triples,
            &declarations,
            tracked(16 << 20),
            counters,
        ),
    ];
    println!(
        "leftover detection on the RdfRead route, {} triples",
        triples.len()
    );
    println!("reading                       best ms   peak heap MiB    entries   refused");
    for reading in &readings {
        println!(
            "{:<28} {:>8.1} {:>15.2} {:>10} {:>9}",
            reading.name,
            reading.best.as_secs_f64() * 1e3,
            reading.peak_bytes as f64 / f64::from(1 << 20),
            reading.entries,
            reading.refused,
        );
        if let Some(stats) = reading.stats {
            println!("    {stats:?}");
        }
    }
}
