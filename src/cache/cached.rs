//! Open a cached sealed index for an input, or build and publish it.
use std::future::Future;
use std::path::Path;

use super::{CacheError, CacheKey, CachePurpose, IndexCache, InputFingerprint};
use crate::index::{GovernedIndexError, ResidencyLimit, RunDestination, SealedQuadIndex};

/// Failure to serve an index through the cache.
#[derive(Debug, thiserror::Error)]
pub enum CachedIndexError {
    /// Fingerprinting or cache management failed.
    #[error(transparent)]
    Cache(#[from] CacheError),
    /// Building or opening the index failed.
    #[error(transparent)]
    Index(#[from] GovernedIndexError),
}

/// Whether an index came from the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheOutcome {
    /// The sealed run was published before; parsing and sorting were skipped.
    Hit,
    /// The run was built and published now.
    Miss,
}

impl IndexCache {
    /// Open the sealed index of `input`, or run `build` to seal it at the
    /// key path and publish it. A corrupt cached run is discarded and rebuilt.
    ///
    /// # Errors
    /// Returns fingerprint, cache or index failures.
    pub async fn index<F, Fut>(
        &self,
        input: &Path,
        residency: ResidencyLimit,
        build: F,
    ) -> Result<(SealedQuadIndex, CacheOutcome), CachedIndexError>
    where
        F: FnOnce(RunDestination) -> Fut,
        Fut: Future<Output = Result<SealedQuadIndex, GovernedIndexError>>,
    {
        let fingerprint = InputFingerprint::of(input).await?;
        let key = CacheKey::derive(&fingerprint, CachePurpose::Index);
        if let Some(path) = self.lookup(key, CachePurpose::Index).await? {
            match SealedQuadIndex::open(&path, residency).await {
                Ok(index) => return Ok((index, CacheOutcome::Hit)),
                Err(GovernedIndexError::Corrupt(_)) => {
                    async_fs_io::remove_if_exists(&path)
                        .await
                        .map_err(CacheError::from)?;
                }
                Err(error) => return Err(error.into()),
            }
        }
        let path = self.path(key, CachePurpose::Index);
        let index = build(RunDestination::new(path.clone(), residency)).await?;
        self.evict(&path).await?;
        Ok((index, CacheOutcome::Miss))
    }
}
