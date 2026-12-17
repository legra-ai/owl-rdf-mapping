//! The sealed sorted-run file: framed index keys plus a sparse offset index.
mod cursor;
mod format;
mod reader;
mod writer;

pub use format::IndexFormatVersion;
pub(crate) use reader::{NumberedKeyStream, RunFile};
pub(crate) use writer::RunWriter;

#[cfg(test)]
mod tests;
