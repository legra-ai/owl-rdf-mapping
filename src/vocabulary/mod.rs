//! A vocabulary typing table: the entity declarations of a set of documents,
//! collected in one streaming pass and served as a [`crate::DeclarationLookup`].
mod digest;
mod error;
mod store;
mod table;

pub use error::VocabularyError;
pub use table::VocabularyTable;

#[cfg(test)]
mod tests;
