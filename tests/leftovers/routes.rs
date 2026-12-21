//! One document graph read through each route.
use std::path::Path;
use std::sync::Arc;

use iri_rfc3987::Iri;
use owl_rdf_mapping::index::{
    GraphDocumentReader, GraphScope, IndexedGraph, MemoryQuadIndexWriter,
};
use owl_rdf_mapping::leftover::{LeftoverBudget, LeftoverSpill, LeftoverStats, TrackedReadError};
use owl_rdf_mapping::{
    CancellationToken, DeclarationLookup, DeclaredKinds, DocumentDeclarations, DocumentItem,
    DocumentReader, Limits, MappingError, ReadError, TrackedGraph,
};
use rdf_structural_model::{GraphName, Quad, Triple};
use sort_governor::{MemoryPressure, SorterConfig, SorterHandle, StaticPressure};

use crate::support::Graph;

/// A failure of the tracked route over the in-memory fixture graph.
pub type TrackedFailure = ReadError<TrackedReadError<std::convert::Infallible>>;

/// A governor that may hold `memory_bytes`, and a row log, both spilling
/// under `scratch`.
pub fn spill(scratch: &Path, memory_bytes: u64) -> LeftoverSpill {
    let pressure: Arc<dyn MemoryPressure> = Arc::new(StaticPressure::new(memory_bytes, 0));
    let sorter = SorterHandle::spawn(
        SorterConfig::from_fd_limit(256),
        160,
        pressure,
        scratch.to_path_buf(),
    );
    LeftoverSpill::new(sorter, scratch)
}

/// What a read reported: every item and every refusal, as sorted
/// renderings, so two routes compare whatever order they scan in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reported {
    pub items: Vec<String>,
    pub refusals: Vec<String>,
    /// The typed refusal of the whole document that ended the stream.
    pub terminal: Option<MappingError>,
}

impl Reported {
    fn of(
        entries: Vec<(Triple, Result<DocumentItem, MappingError>)>,
        terminal: Option<MappingError>,
    ) -> Self {
        // bounded: one test document.
        let (mut items, mut refusals) = (Vec::new(), Vec::new());
        for (root, outcome) in entries {
            match outcome {
                Ok(item) => items.push(format!("{item:?}")),
                Err(error) => refusals.push(format!("{error:?} at {root:?}")),
            }
        }
        items.sort();
        refusals.sort();
        Self {
            items,
            refusals,
            terminal,
        }
    }

    /// The triples refused with `kind`, by the `Debug` name of the error.
    pub fn refused_as(&self, kind: &str) -> usize {
        self.refusals
            .iter()
            .filter(|refusal| refusal.starts_with(kind))
            .count()
    }

    /// Whether `triple` was refused with the error named `kind`.
    pub fn refuses(&self, kind: &str, triple: &Triple) -> bool {
        self.refusals.contains(&format!("{kind} at {triple:?}"))
    }

    /// Assert that `self` reports what `expected` does, showing only the
    /// entries that differ.
    pub fn assert_same(&self, expected: &Self, case: &str) {
        let only = |one: &[String], other: &[String]| -> Vec<String> {
            let mut other = other.to_vec();
            // bounded: one test document.
            let mut only = Vec::new();
            for entry in one {
                match other.iter().position(|candidate| candidate == entry) {
                    Some(at) => drop(other.swap_remove(at)),
                    None => only.push(entry.clone()),
                }
            }
            only
        };
        let short = |entries: Vec<String>| -> Vec<String> {
            entries
                .into_iter()
                .map(|entry| entry.chars().take(160).collect())
                .collect()
        };
        assert!(
            self == expected,
            "{case}:\nended with {:?}, the index with {:?}\n\
             refused only here: {:#?}\nrefused only by the index: {:#?}\n\
             items only here: {:#?}\nitems only from the index: {:#?}",
            self.terminal,
            expected.terminal,
            short(only(&self.refusals, &expected.refusals)),
            short(only(&expected.refusals, &self.refusals)),
            short(only(&self.items, &expected.items)),
            short(only(&expected.items, &self.items)),
        );
    }

    /// The triples refused as left over.
    pub fn leftover_count(&self) -> usize {
        self.refused_as("Unconsumed") + self.refused_as("AnnotatedTripleAbsent")
    }
}

/// The read of `triples` through a `TrackedGraph` over a plain `RdfRead`.
pub struct Tracked {
    pub reported: Reported,
    pub leftovers: Vec<Triple>,
    pub stats: LeftoverStats,
}

impl Tracked {
    /// Read with a 64 MiB governor and the default window.
    pub async fn read(triples: Vec<Triple>) -> Self {
        Self::read_within(triples, 64 << 20, LeftoverBudget::DEFAULT)
            .await
            .expect("tracked read")
    }

    /// Read with a governor of `memory_bytes` and the window `budget`.
    pub async fn read_within(
        triples: Vec<Triple>,
        memory_bytes: u64,
        budget: LeftoverBudget,
    ) -> Result<Self, TrackedFailure> {
        let scratch = tempfile::tempdir().expect("tempdir");
        Self::read_with(triples, &spill(scratch.path(), memory_bytes), budget).await
    }

    /// Read spilling to `spill`, with the window `budget`.
    pub async fn read_with(
        triples: Vec<Triple>,
        spill: &LeftoverSpill,
        budget: LeftoverBudget,
    ) -> Result<Self, TrackedFailure> {
        // A cursor serves distinct triples; a parsed fixture may repeat one.
        // bounded: one test document.
        let mut distinct: Vec<Triple> = Vec::new();
        for triple in triples {
            if !distinct.contains(&triple) {
                distinct.push(triple);
            }
        }
        let graph = TrackedGraph::new(Graph::new(distinct), spill, budget);
        let (limits, cancellation) = (Limits::default(), CancellationToken::default());
        let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
        // bounded: one test document.
        let mut entries = Vec::new();
        let terminal = loop {
            match reader.next().await {
                Ok(Some(entry)) => {
                    let (root, outcome) = entry.into_parts();
                    entries.push((root.to_triple(), outcome));
                }
                Ok(None) => break None,
                Err(ReadError::Mapping(refusal)) => break Some(refusal),
                Err(access) => return Err(access),
            }
        };
        assert_eq!(
            reader.coverage().is_some(),
            terminal.is_none(),
            "a read has a coverage when its document was not refused"
        );
        let leftovers = entries
            .iter()
            .filter(|(_, outcome)| matches!(outcome, Err(MappingError::Unconsumed)))
            .map(|(root, _)| root.clone())
            .collect();
        Ok(Self {
            reported: Reported::of(entries, terminal),
            leftovers,
            stats: graph.stats().await,
        })
    }
}

/// Why the stand-in closure store of [`unreachable_lookup`] failed.
#[derive(Debug, PartialEq, Eq)]
pub struct ClosureUnreachable;

/// A declaration lookup whose store cannot be reached: its error type is
/// its own, not the tracked graph's.
struct UnreachableLookup;

impl DeclarationLookup for UnreachableLookup {
    type Error = ClosureUnreachable;

    async fn declared_kinds(&self, _: &Iri<String>) -> Result<DeclaredKinds, ClosureUnreachable> {
        Err(ClosureUnreachable)
    }
}

/// Read `triples` through a tracked graph under a lookup that fails, and
/// return what ended the read. The lookup's error needs no wrapping in
/// [`TrackedReadError`]: it arrives in its own variant.
pub async fn unreachable_lookup(
    triples: Vec<Triple>,
) -> Option<ReadError<TrackedReadError<std::convert::Infallible>, ClosureUnreachable>> {
    let scratch = tempfile::tempdir().expect("tempdir");
    let spill = spill(scratch.path(), 64 << 20);
    let graph = TrackedGraph::new(Graph::new(triples), &spill, LeftoverBudget::DEFAULT);
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let mut reader = DocumentReader::new(&graph, &UnreachableLookup, &limits, &cancellation);
    loop {
        match reader.next().await {
            Ok(Some(_)) => {}
            Ok(None) => return None,
            Err(error) => return Some(error),
        }
    }
}

/// The read of `triples` through an in-memory index.
pub async fn indexed(triples: Vec<Triple>) -> Reported {
    let mut writer = MemoryQuadIndexWriter::new(GraphScope::Union);
    for triple in triples {
        writer.push(Quad::new(triple, GraphName::Default)).unwrap();
    }
    let index = writer.finish().unwrap();
    let graph = IndexedGraph::new(&index, GraphName::Default);
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let mut reader =
        GraphDocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
    // bounded: one test document.
    let mut entries = Vec::new();
    let terminal = loop {
        match reader.next().await {
            Ok(Some(entry)) => {
                let (root, outcome) = entry.into_parts().1.into_parts();
                entries.push((root.to_triple(), outcome));
            }
            Ok(None) => break None,
            Err(ReadError::Mapping(refusal)) => break Some(refusal),
            Err(access) => panic!("indexed read: {access:?}"),
        }
    };
    Reported::of(entries, terminal)
}
