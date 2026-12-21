//! OWL 2 structural <-> RDF graph mapping cost against horned-owl's RDF
//! reader and writer (`horned_owl::io::rdf`), a comparison-only
//! dev-dependency.
//!
//! `read` maps already parsed triples to axioms, `read-rdfxml` parses
//! horned-owl's RDF/XML rendering of the corpus with oxrdfio (the parser
//! horned-owl uses) on both sides and maps it, and `write` maps axioms to RDF
//! triples counted by a discarding sink.
//!
//! Run with `cargo bench --bench comparison`. `BENCH_CLASSES` sets the corpus
//! size; without `--bench`, as under `cargo test`, a small corpus runs as a
//! smoke test. `BENCH_RESULTS=<path>` writes one TSV row per subject for
//! `scripts/competitor_watch.py`. `BENCH_SUBJECT=<index>` runs only that
//! subject repeatedly, for a profiler. `BENCH_LEFTOVERS=1` instead reports
//! what left-over detection costs on the `RdfRead` route.

mod convert;
mod corpus;
mod graph;
mod horned;
mod leftovers;
mod measure;
mod ours;
mod subjects;
mod workload;

use measure::{Measurement, PeakAllocator};
use subjects::Subject;
use workload::Workload;

#[global_allocator]
static ALLOCATOR: PeakAllocator = PeakAllocator::new();

fn main() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("tokio current-thread runtime");
    let workload = Workload::new(corpus::Corpus::from_env(), &runtime);
    println!(
        "corpus: {} classes, {} triples, {} axioms, {} RDF/XML bytes",
        workload.corpus.classes(),
        workload.triples.len(),
        workload.axioms.len(),
        workload.rdfxml.len()
    );
    if std::env::var_os("BENCH_LEFTOVERS").is_some() {
        leftovers::report(&ALLOCATOR, &workload.triples);
        return;
    }
    if let Some(subject) = Subject::from_env() {
        for _ in 0..10 {
            workload.run(&runtime, subject);
        }
        return;
    }
    println!("{}", Measurement::HEADER);
    let rows: Vec<Measurement> = Subject::ALL
        .into_iter()
        .map(|subject| workload.measure(&ALLOCATOR, &runtime, subject))
        .collect();
    for pair in rows.chunks(2) {
        assert_eq!(
            pair[0].items, pair[1].items,
            "the subjects of one operation disagree"
        );
    }
    for row in &rows {
        println!("{row}");
    }
    if let Some(path) = std::env::var_os("BENCH_RESULTS") {
        let tsv: String = std::iter::once(Measurement::TSV_HEADER.to_owned())
            .chain(rows.iter().map(Measurement::tsv))
            .collect();
        std::fs::write(path, tsv).expect("write BENCH_RESULTS");
    }
}
