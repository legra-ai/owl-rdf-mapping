//! A bounded on-disk cache of sealed index runs keyed by cheap input
//! fingerprints, so a warm run skips parsing and sorting entirely.
mod attributes;
mod cached;
mod document;
mod entry_file;
mod error;
mod fingerprint;
mod key;
mod pack;
mod store;
mod vocabulary;

pub use attributes::{FileIdentity, FileSecurity, FileSize, FileTimes};
pub use cached::{CacheOutcome, CachedIndexError};
pub use document::{CachedDocumentError, DocumentEntry};
pub(crate) use entry_file::EntryFile;
pub use error::CacheError;
pub use fingerprint::{CanonicalPath, EdgeBytes, InputFingerprint};
pub use key::{CacheKey, CachePurpose, MapperVersion};
pub use store::{CacheBudget, IndexCache};
pub use vocabulary::CachedVocabularyError;

#[cfg(test)]
mod tests;
