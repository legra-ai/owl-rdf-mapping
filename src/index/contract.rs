//! The pluggable index contract.
use std::future::Future;

use futures_core::Stream;
use iri_rfc3987::Iri;
use rdf_structural_model::{GraphName, Quad, Subject, Term};

use super::IndexEntry;

/// Accepts the quads of one dataset, in any order, and seals them.
///
/// Triple-only readers wrap each triple as a default-graph quad.
pub trait QuadIndexWriter {
    /// Backend failure.
    type Error;
    /// The sealed, read-only index.
    type Index: QuadIndex<Error = Self::Error>;

    /// Add one quad. RDF set semantics apply: repeated quads are kept once.
    fn insert(&mut self, quad: Quad) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// Sort, deduplicate and seal the accepted quads.
    fn seal(self) -> impl Future<Output = Result<Self::Index, Self::Error>> + Send;
}

/// A sealed dataset index sorted by (graph, [`super::PhaseRank`], subject).
///
/// Within one graph and rank all entries of a subject are contiguous and its
/// `rdf:type` edges come first; see [`super::EdgeClass`].
pub trait QuadIndex: Sync {
    /// Backend failure.
    type Error: Send;
    /// The stream of distinct stored graph names, in sort order.
    type Graphs<'a>: Stream<Item = Result<GraphName, Self::Error>> + Unpin + Send
    where
        Self: 'a;
    /// An ordered stream of entries.
    type Entries<'a>: Stream<Item = Result<IndexEntry, Self::Error>> + Unpin + Send
    where
        Self: 'a;

    /// Stream every graph name that holds at least one entry.
    fn graphs(&self) -> impl Future<Output = Result<Self::Graphs<'_>, Self::Error>> + Send;

    /// Stream every entry of `graph` in sort order.
    fn roots(
        &self,
        graph: &GraphName,
    ) -> impl Future<Output = Result<Self::Entries<'_>, Self::Error>> + Send;

    /// Seek the group of `subject` in `graph`: its edges at every rank, in
    /// rank order, including reification backlinks. An absent subject yields
    /// an empty stream.
    fn group(
        &self,
        graph: &GraphName,
        subject: &Subject,
    ) -> impl Future<Output = Result<Self::Entries<'_>, Self::Error>> + Send;

    /// Seek the outgoing edges of `subject` in `graph` whose predicate and
    /// object equal `predicate` and `object` where given, in group order.
    /// Backlinks are excluded. An implementation narrows the seek by the
    /// predicate's [`super::EdgeClass`] and filters before materializing an
    /// entry, so a probe costs the matching edges, not the group.
    fn outgoing(
        &self,
        graph: &GraphName,
        subject: &Subject,
        predicate: Option<&Iri<String>>,
        object: Option<&Term>,
    ) -> impl Future<Output = Result<Self::Entries<'_>, Self::Error>> + Send;

    /// Seek only the reification backlinks stored under `subject` in
    /// `graph`: the [`super::EdgeClass::AnnotatedBy`] tail of its body group.
    /// An axiom's descriptors are found without reading the subject's
    /// outgoing edges.
    fn backlinks(
        &self,
        graph: &GraphName,
        subject: &Subject,
    ) -> impl Future<Output = Result<Self::Entries<'_>, Self::Error>> + Send;
}
