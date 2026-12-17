//! How a dataset's graphs are placed in an index.
use rdf_structural_model::GraphName;

/// Graph placement chosen when a writer is created.
///
/// OWL 2 maps a plain RDF document as one graph. A dataset reader may keep
/// each named graph apart, or merge all graphs into the default graph so
/// that the union is mapped, as the OWL 2 mapping requires for a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GraphScope {
    /// Keep every quad in its own graph.
    #[default]
    PerGraph,
    /// Place every quad in the default graph.
    Union,
}

impl GraphScope {
    /// The graph a quad of `graph` is stored in.
    #[must_use]
    pub fn place(self, graph: GraphName) -> GraphName {
        match self {
            Self::PerGraph => graph,
            Self::Union => GraphName::Default,
        }
    }
}
