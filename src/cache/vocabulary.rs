//! Cached per-input vocabulary tables.
use std::future::Future;
use std::path::Path;

use super::{CacheError, CacheKey, CacheOutcome, CachePurpose, IndexCache, InputFingerprint};
use crate::vocabulary::{VocabularyError, VocabularyTable};

/// Failure to serve a vocabulary table through the cache.
#[derive(Debug, thiserror::Error)]
pub enum CachedVocabularyError<E> {
    /// Fingerprinting or cache management failed.
    #[error(transparent)]
    Cache(#[from] CacheError),
    /// Storing or loading the table failed.
    #[error(transparent)]
    Vocabulary(VocabularyError),
    /// Collecting the table from the input failed.
    #[error("collecting the vocabulary failed")]
    Build(#[source] E),
}

impl IndexCache {
    /// Load the vocabulary table of `input`, or run `build` to collect it and
    /// publish it. A corrupt cached table is discarded and collected again.
    ///
    /// # Errors
    /// Returns fingerprint, cache, persistence or `build` failures.
    pub async fn vocabulary<F, Fut, E>(
        &self,
        input: &Path,
        build: F,
    ) -> Result<(VocabularyTable, CacheOutcome), CachedVocabularyError<E>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<VocabularyTable, E>>,
    {
        let fingerprint = InputFingerprint::of(input).await?;
        let key = CacheKey::derive(&fingerprint, CachePurpose::Declarations);
        if let Some(path) = self.lookup(key, CachePurpose::Declarations).await? {
            match VocabularyTable::load(&path).await {
                Ok(table) => return Ok((table, CacheOutcome::Hit)),
                Err(VocabularyError::Corrupt(_) | VocabularyError::Read(_)) => {
                    async_fs_io::remove_if_exists(&path)
                        .await
                        .map_err(CacheError::from)?;
                }
                Err(error) => return Err(CachedVocabularyError::Vocabulary(error)),
            }
        }
        let table = build().await.map_err(CachedVocabularyError::Build)?;
        let path = self.path(key, CachePurpose::Declarations);
        table
            .store(&path)
            .await
            .map_err(CachedVocabularyError::Vocabulary)?;
        self.evict(&path).await?;
        Ok((table, CacheOutcome::Miss))
    }
}
