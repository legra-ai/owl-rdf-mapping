//! The quad index of one RDF document's default graph.

use owl_structural_model::{DeclarationFacts, FormatError};
use rdf_structural_model::{GraphName, Quad, Triple};

use super::{declarations::DeclarationCollector, failure::Failure};
use crate::index::{GraphScope, MemoryQuadIndex, MemoryQuadIndexWriter};

/// Builds a document's index and collects its declarations in one pass.
pub(super) struct DocumentIndexWriter {
    writer: MemoryQuadIndexWriter,
    declarations: DeclarationCollector,
}

impl DocumentIndexWriter {
    pub(super) fn new() -> Self {
        Self {
            writer: MemoryQuadIndexWriter::new(GraphScope::PerGraph),
            declarations: DeclarationCollector::default(),
        }
    }

    /// Add a default-graph triple.
    pub(super) fn insert(&mut self, triple: Triple) -> Result<(), FormatError> {
        self.declarations.observe(&triple);
        self.writer
            .push(Quad::new(triple, GraphName::Default))
            .map_err(Failure::into_format_error)
    }

    /// The sealed index and the declarations of the document.
    pub(super) fn finish(self) -> Result<(MemoryQuadIndex, DeclarationFacts), FormatError> {
        let index = self.writer.finish().map_err(Failure::into_format_error)?;
        Ok((index, self.declarations.into_facts()))
    }
}
