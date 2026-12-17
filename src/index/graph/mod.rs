//! One graph of a sealed [`super::QuadIndex`] served as an [`crate::RdfRead`].
mod cursor;
mod error;
mod reader;
mod scan;
mod tagged;

pub use cursor::IndexedCursor;
pub use error::IndexedReadError;
pub use reader::IndexedGraph;
pub use tagged::{GraphDocumentReader, GraphEntry};
