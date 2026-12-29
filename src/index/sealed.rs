//! A sealed run file served from memory when small, from disk otherwise.
use std::cmp::Ordering;
use std::ops::Range;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use futures_core::Stream;
use futures_util::{StreamExt, TryStreamExt, stream};
use iri_rfc3987::Iri;
use rdf_structural_model::{GraphName, Subject, Term};

use super::run::RunFile;
use super::{
    EdgeClass, EntryOrdinal, GovernedIndexError, GraphKey, IndexKey, MemoryQuadIndex, PhaseRank,
    QuadIndex, ServedEdge, ServedEntry, SubjectKey,
};

/// The largest run, in records, that a sealed index loads into memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResidencyLimit(u64);

impl ResidencyLimit {
    /// Keep runs of at most `records` records in memory.
    #[must_use]
    pub const fn records(records: u64) -> Self {
        Self(records)
    }

    /// Always read from disk.
    pub const DISK: Self = Self(0);
}

impl Default for ResidencyLimit {
    /// About 64 MiB of keys at typical OWL key sizes.
    fn default() -> Self {
        Self(1 << 19)
    }
}

/// A sealed quad index over a run file.
#[derive(Debug)]
pub enum SealedQuadIndex {
    /// The run, loaded into memory.
    Memory(MemoryQuadIndex),
    /// The run, read from disk through its sparse index.
    Disk(RunFileIndex),
}

/// A disk-resident run file.
#[derive(Debug)]
pub struct RunFileIndex(RunFile);

impl SealedQuadIndex {
    /// Open a run file, loading it when it has at most `residency` records.
    ///
    /// # Errors
    /// Returns I/O or format failures.
    pub async fn open(path: &Path, residency: ResidencyLimit) -> Result<Self, GovernedIndexError> {
        let run = RunFile::open(path).await?;
        if run.records() > residency.0 {
            return Ok(Self::Disk(RunFileIndex(run)));
        }
        // bounded: at most `residency` records, by the check above.
        let keys: Vec<IndexKey> = run.all().try_collect().await?;
        Ok(Self::Memory(MemoryQuadIndex::from_keys(keys)?))
    }

    /// The run file path when served from disk.
    #[must_use]
    pub fn disk_path(&self) -> Option<&Path> {
        match self {
            Self::Memory(_) => None,
            Self::Disk(run) => Some(run.0.path()),
        }
    }
}

/// An ordered entry stream of a sealed index.
pub type SealedEntries<'a> =
    Pin<Box<dyn Stream<Item = Result<ServedEntry<'a>, GovernedIndexError>> + Send + 'a>>;

/// The distinct graph names of a sealed index.
pub type SealedGraphs<'a> =
    Pin<Box<dyn Stream<Item = Result<GraphName, GovernedIndexError>> + Send + 'a>>;

impl QuadIndex for SealedQuadIndex {
    type Error = GovernedIndexError;
    type Graphs<'a> = SealedGraphs<'a>;
    type Entries<'a> = SealedEntries<'a>;

    fn entry_count(&self) -> u64 {
        match self {
            Self::Memory(index) => index.entry_count(),
            Self::Disk(run) => run.0.records(),
        }
    }

    async fn ordinals(&self, graph: &GraphName) -> Result<Range<u64>, Self::Error> {
        match self {
            Self::Memory(index) => Ok(index.ordinals(graph).await?),
            Self::Disk(run) => {
                let graph = GraphKey::of(graph)?;
                Ok(run.0.ordinals(move |key| key.cmp_graph(&graph)).await?)
            }
        }
    }

    async fn entry_at(
        &self,
        ordinal: EntryOrdinal,
    ) -> Result<Option<ServedEntry<'_>>, Self::Error> {
        match self {
            Self::Memory(index) => Ok(index.entry_at(ordinal).await?),
            Self::Disk(run) => match run.0.key_at(ordinal.get()).await? {
                Some(key) => Ok(Some(ServedEntry::owned(key.entry()?, ordinal))),
                None => Ok(None),
            },
        }
    }

    fn spill_directory(&self) -> Option<&Path> {
        self.disk_path().and_then(Path::parent)
    }

    async fn graphs(&self) -> Result<Self::Graphs<'_>, Self::Error> {
        match self {
            Self::Memory(index) => Ok(Box::pin(index.graphs().await?.map_err(Into::into))),
            Self::Disk(run) => {
                let keys = run.0.all();
                Ok(Box::pin(keys.try_filter_map({
                    let mut last: Option<GraphKey> = None;
                    move |key| {
                        let fresh = last.as_ref() != Some(key.graph());
                        let graph = key.graph().clone();
                        last = Some(graph.clone());
                        async move { Ok(if fresh { Some(graph.graph()?) } else { None }) }
                    }
                })))
            }
        }
    }

    async fn roots(&self, graph: &GraphName) -> Result<Self::Entries<'_>, Self::Error> {
        match self {
            Self::Memory(index) => Ok(Box::pin(index.roots(graph).await?.map_err(Into::into))),
            Self::Disk(run) => {
                let graph = GraphKey::of(graph)?;
                Ok(decoded(
                    run.0.numbered(Arc::new(move |key| key.cmp_graph(&graph))),
                ))
            }
        }
    }

    async fn group(
        &self,
        graph: &GraphName,
        subject: &Subject,
    ) -> Result<Self::Entries<'_>, Self::Error> {
        match self {
            Self::Memory(index) => Ok(Box::pin(
                index.group(graph, subject).await?.map_err(Into::into),
            )),
            Self::Disk(run) => {
                let graph = GraphKey::of(graph)?;
                let key = SubjectKey::of(subject)?;
                // bounded: at most one range per phase rank.
                let ranges: Vec<_> = PhaseRank::ALL
                    .into_iter()
                    .filter(|rank| rank.admits(subject))
                    .map(|rank| {
                        let (graph, key) = (graph.clone(), key.clone());
                        let order = move |entry: &IndexKey| -> Ordering {
                            entry.cmp_group(&graph, rank, &key)
                        };
                        run.0.numbered(Arc::new(order))
                    })
                    .collect();
                Ok(decoded(Box::pin(stream::iter(ranges).flatten())))
            }
        }
    }

    async fn outgoing(
        &self,
        graph: &GraphName,
        subject: &Subject,
        predicate: Option<&Iri<String>>,
        object: Option<&Term>,
    ) -> Result<Self::Entries<'_>, Self::Error> {
        match self {
            Self::Memory(index) => Ok(Box::pin(
                index
                    .outgoing(graph, subject, predicate, object)
                    .await?
                    .map_err(Into::into),
            )),
            Self::Disk(_) => {
                let (predicate, object) = (predicate.cloned(), object.cloned());
                let group = self.group(graph, subject).await?;
                Ok(Box::pin(group.try_filter(move |entry| {
                    let keep = match entry.edge() {
                        ServedEdge::Outgoing(row) => {
                            predicate
                                .as_ref()
                                .is_none_or(|value| value == row.predicate())
                                && object.as_ref().is_none_or(|value| value == row.object())
                        }
                        ServedEdge::AnnotatedBy(_) => false,
                    };
                    std::future::ready(keep)
                })))
            }
        }
    }

    async fn backlinks(
        &self,
        graph: &GraphName,
        subject: &Subject,
    ) -> Result<Self::Entries<'_>, Self::Error> {
        match self {
            Self::Memory(index) => Ok(Box::pin(
                index.backlinks(graph, subject).await?.map_err(Into::into),
            )),
            Self::Disk(run) => Self::disk_backlinks(run, graph, subject).await,
        }
    }

    async fn annotations_of(
        &self,
        graph: &GraphName,
        source: &Subject,
        target: &Term,
    ) -> Result<Self::Entries<'_>, Self::Error> {
        match self {
            Self::Memory(index) => {
                let entries = index.annotations_of(graph, source, target).await?;
                Ok(Box::pin(entries.map_err(Into::into)))
            }
            Self::Disk(run) => Self::disk_backlinks(run, graph, source).await,
        }
    }
}

impl SealedQuadIndex {
    async fn disk_backlinks<'a>(
        run: &RunFileIndex,
        graph: &GraphName,
        subject: &Subject,
    ) -> Result<SealedEntries<'a>, GovernedIndexError> {
        let graph = GraphKey::of(graph)?;
        let key = SubjectKey::of(subject)?;
        let order = move |entry: &IndexKey| -> Ordering {
            entry.cmp_class(&graph, PhaseRank::Body, &key, EdgeClass::AnnotatedBy)
        };
        Ok(decoded(run.0.numbered(Arc::new(order))))
    }
}

fn decoded<'a>(keys: super::run::NumberedKeyStream) -> SealedEntries<'a> {
    Box::pin(keys.and_then(|(ordinal, key)| async move {
        Ok(ServedEntry::owned(key.entry()?, EntryOrdinal::new(ordinal)))
    }))
}
