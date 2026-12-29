//! A store that builds every row it serves.
use std::sync::atomic::{AtomicUsize, Ordering};

use owl_rdf_mapping::{
    Pattern, RdfRead, Row, TripleCursor,
    index::{IndexedGraph, MemoryQuadIndex},
};
use rdf_structural_model::GraphName;

/// A store that builds the terms of every row it serves, as one on disk does,
/// and counts its queries.
pub struct Building<'a> {
    graph: IndexedGraph<'a, MemoryQuadIndex>,
    queries: AtomicUsize,
}

impl<'a> Building<'a> {
    pub fn new(index: &'a MemoryQuadIndex) -> Self {
        Self {
            graph: IndexedGraph::new(index, GraphName::Default),
            queries: AtomicUsize::new(0),
        }
    }

    /// How many queries were asked.
    pub fn queries(&self) -> usize {
        self.queries.load(Ordering::Relaxed)
    }
}

pub struct BuildingCursor<'a>(<IndexedGraph<'a, MemoryQuadIndex> as RdfRead>::Cursor<'a>);

impl<'a> TripleCursor<'a> for BuildingCursor<'a> {
    type Error = <IndexedGraph<'a, MemoryQuadIndex> as RdfRead>::Error;
    async fn next(&mut self) -> Result<Option<Row<'a>>, Self::Error> {
        let row = self.0.next().await?;
        Ok(row.map(|row| Row::shared(row.to_triple())))
    }
}

impl RdfRead for Building<'_> {
    type Error = <IndexedGraph<'static, MemoryQuadIndex> as RdfRead>::Error;
    type Cursor<'b>
        = BuildingCursor<'b>
    where
        Self: 'b;
    async fn query(
        &self,
        pattern: Pattern<'_>,
        max_term_bytes: usize,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        self.queries.fetch_add(1, Ordering::Relaxed);
        self.graph
            .query(pattern, max_term_bytes)
            .await
            .map(BuildingCursor)
    }
}
