//! Cached images of in-memory indexes.
use std::future::Future;
use std::path::Path;

use async_fs_io::{AsyncFile, FsError};

use super::{CacheError, CacheKey, CacheOutcome, CachePurpose, IndexCache, InputFingerprint};
use crate::index::{IndexCodecError, MemoryQuadIndex};

/// Failure to serve an in-memory index through the cache.
#[derive(Debug, thiserror::Error)]
pub enum CachedMemoryIndexError<E> {
    /// Fingerprinting or cache management failed.
    #[error(transparent)]
    Cache(#[from] CacheError),
    /// Encoding the index image failed.
    #[error(transparent)]
    Image(IndexCodecError),
    /// Building the index failed.
    #[error("building the index failed")]
    Build(#[source] E),
}

impl IndexCache {
    /// Load the in-memory index of `input` from its cached image, or run
    /// `build` and publish its image. A torn or altered image is discarded
    /// and built again. The image is derived data and is not synced.
    ///
    /// # Errors
    /// Returns fingerprint, cache, image or `build` failures.
    pub async fn memory_index<F, Fut, E>(
        &self,
        input: &Path,
        build: F,
    ) -> Result<(MemoryQuadIndex, CacheOutcome), CachedMemoryIndexError<E>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<MemoryQuadIndex, E>>,
    {
        let fingerprint = InputFingerprint::of(input).await?;
        let key = CacheKey::derive(&fingerprint, CachePurpose::MemoryIndex);
        if let Some(path) = self.lookup(key, CachePurpose::MemoryIndex).await? {
            if let Some(index) = load(&path).await? {
                return Ok((index, CacheOutcome::Hit));
            }
            async_fs_io::remove_if_exists(&path)
                .await
                .map_err(CacheError::from)?;
        }
        let index = build().await.map_err(CachedMemoryIndexError::Build)?;
        let image = index.to_image().map_err(CachedMemoryIndexError::Image)?;
        let path = self.path(key, CachePurpose::MemoryIndex);
        publish(&path, &image).await.map_err(CacheError::from)?;
        self.evict(&path).await?;
        Ok((index, CacheOutcome::Miss))
    }
}

/// The index of a stored image, or `None` when the image is not valid.
async fn load(path: &Path) -> Result<Option<MemoryQuadIndex>, CacheError> {
    // One blocking job reads the whole image, which is decoded at once.
    let bytes = AsyncFile::open(path)
        .await?
        .with_blocking_io(|file| {
            let len = usize::try_from(file.metadata()?.len()).unwrap_or(usize::MAX);
            file.read_bounded(len)
        })
        .await?;
    Ok(MemoryQuadIndex::from_image(&bytes).ok())
}

/// Write `image` under a unique temporary name and rename it to `path`.
async fn publish(path: &Path, image: &[u8]) -> Result<(), FsError> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}.partial", uuid::Uuid::new_v4()));
    let partial = path.with_file_name(name);
    let written = async {
        let mut file = AsyncFile::create_new(&partial).await?;
        file.write_all(image).await?;
        file.flush().await
    }
    .await;
    if let Err(error) = written {
        async_fs_io::remove_if_exists(&partial).await?;
        return Err(error);
    }
    async_fs_io::rename(&partial, path).await
}
