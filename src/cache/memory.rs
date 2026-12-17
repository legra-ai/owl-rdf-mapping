//! Cached images of in-memory indexes.
use std::future::Future;
use std::path::Path;

use super::entry_file::EntryFile;
use super::{CacheError, CacheKey, CacheOutcome, CachePurpose, IndexCache, InputFingerprint};
use crate::index::{IndexCodecError, MemoryIndexImage, MemoryQuadIndex};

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
    /// Returns cache, image or `build` failures.
    pub async fn memory_index<F, Fut, E>(
        &self,
        input: &InputFingerprint,
        build: F,
    ) -> Result<(MemoryQuadIndex, CacheOutcome), CachedMemoryIndexError<E>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<MemoryQuadIndex, E>>,
    {
        let key = CacheKey::derive(input, CachePurpose::MemoryIndex);
        let path = self.path(key, CachePurpose::MemoryIndex);
        match load(&path).await? {
            Stored::Valid(index) => return Ok((*index, CacheOutcome::Hit)),
            Stored::Invalid => async_fs_io::remove_if_exists(&path)
                .await
                .map_err(CacheError::from)?,
            Stored::Absent => {}
        }
        let index = build().await.map_err(CachedMemoryIndexError::Build)?;
        let image = index.to_image().map_err(CachedMemoryIndexError::Image)?;
        self.publish_memory_image(input, image).await?;
        Ok((index, CacheOutcome::Miss))
    }

    /// Publish `image` as the cached in-memory index of `input`, as
    /// [`Self::memory_index`] does after a build; for a caller that builds
    /// the image without a sealed index
    /// ([`crate::index::MemoryQuadIndexWriter::into_image`]).
    ///
    /// # Errors
    /// Returns filesystem failures.
    pub async fn publish_memory_image(
        &self,
        input: &InputFingerprint,
        image: MemoryIndexImage,
    ) -> Result<(), CacheError> {
        let path = self.path(
            CacheKey::derive(input, CachePurpose::MemoryIndex),
            CachePurpose::MemoryIndex,
        );
        let bytes = image.into_bytes();
        let published = bytes.len() as u64;
        EntryFile::new(&path).publish(bytes).await?;
        self.evict(&path, published).await
    }
}

/// What the cache holds under one image path.
enum Stored {
    /// No image: a miss.
    Absent,
    /// An image that fails its checks: discarded and built again.
    Invalid,
    /// A valid image, boxed: the other outcomes carry nothing.
    Valid(Box<MemoryQuadIndex>),
}

/// The stored image at `path`, read in one blocking job: an absent image
/// costs one failed open, not a separate existence check.
async fn load(path: &Path) -> Result<Stored, CacheError> {
    let Some(bytes) = EntryFile::new(path).read().await? else {
        return Ok(Stored::Absent);
    };
    Ok(MemoryQuadIndex::from_image(&bytes)
        .map_or(Stored::Invalid, |index| Stored::Valid(Box::new(index))))
}
