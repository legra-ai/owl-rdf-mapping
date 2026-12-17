//! Document entries: each document's declaration table and the image of
//! its in-memory index, held as one record of the cache's pack.
//!
//! A record frames the table before the image, and each carries its own
//! digest, so a section is checked only when it is read: collecting
//! declarations reads the header and the table, never the index.
use std::future::Future;

use super::pack::Sections;
use super::store::Published;
use super::{CacheError, CacheKey, CacheOutcome, CachePurpose, IndexCache, InputFingerprint};
use crate::index::{IndexCodecError, MemoryIndexImage, MemoryQuadIndex};
use crate::vocabulary::{VocabularyError, VocabularyTable};

/// Failure to serve a document entry through the cache.
#[derive(Debug, thiserror::Error)]
pub enum CachedDocumentError<E> {
    /// Cache management failed.
    #[error(transparent)]
    Cache(#[from] CacheError),
    /// Encoding the index image failed.
    #[error(transparent)]
    Image(IndexCodecError),
    /// Encoding the declaration table failed.
    #[error(transparent)]
    Vocabulary(VocabularyError),
    /// Building the entry failed.
    #[error("building the document entry failed")]
    Build(#[source] E),
}

/// What one document publishes to the cache: its declaration table and the
/// image of its in-memory index.
#[derive(Debug)]
pub struct DocumentEntry {
    declarations: VocabularyTable,
    image: MemoryIndexImage,
}

impl DocumentEntry {
    /// The entry of a document declaring `declarations` and indexed as
    /// `image`.
    #[must_use]
    pub fn new(declarations: VocabularyTable, image: MemoryIndexImage) -> Self {
        Self {
            declarations,
            image,
        }
    }

    /// The stored declaration table, and the table back.
    fn into_parts(self) -> Result<(Vec<u8>, MemoryIndexImage, VocabularyTable), VocabularyError> {
        Ok((self.declarations.image()?, self.image, self.declarations))
    }
}

impl IndexCache {
    /// The declaration table of `input` from its cached document entry, or
    /// run `build` and publish the entry it returns. A torn or altered entry
    /// is discarded and built again. The entry is derived data and is not
    /// synced.
    ///
    /// # Errors
    /// Returns cache, encoding or `build` failures.
    pub async fn document_declarations<F, Fut, E>(
        &self,
        input: &InputFingerprint,
        build: F,
    ) -> Result<(VocabularyTable, CacheOutcome), CachedDocumentError<E>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<DocumentEntry, E>>,
    {
        let key = Self::document_key(input);
        let pack = self.pack();
        if let Some(stored) = pack
            .get(key, Sections::Declarations)
            .await
            .map_err(CacheError::from)?
        {
            match VocabularyTable::from_image(stored.declarations()) {
                Ok(declarations) => return Ok((declarations, CacheOutcome::Hit)),
                Err(_) => pack.forget(key).await.map_err(CacheError::from)?,
            }
        }
        let entry = build().await.map_err(CachedDocumentError::Build)?;
        Ok((self.publish(key, entry).await?, CacheOutcome::Miss))
    }

    /// The in-memory index of `input` from its cached document entry, or run
    /// `build` for the index and its declaration table and publish both. A
    /// torn or altered entry is discarded and built again.
    ///
    /// # Errors
    /// Returns cache, encoding or `build` failures.
    pub async fn document_index<F, Fut, E>(
        &self,
        input: &InputFingerprint,
        build: F,
    ) -> Result<(MemoryQuadIndex, CacheOutcome), CachedDocumentError<E>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<(MemoryQuadIndex, VocabularyTable), E>>,
    {
        let key = Self::document_key(input);
        let pack = self.pack();
        if let Some(stored) = pack
            .get(key, Sections::Both)
            .await
            .map_err(CacheError::from)?
        {
            match MemoryQuadIndex::from_image(stored.index()) {
                Ok(index) => return Ok((index, CacheOutcome::Hit)),
                Err(_) => pack.forget(key).await.map_err(CacheError::from)?,
            }
        }
        let (index, declarations) = build().await.map_err(CachedDocumentError::Build)?;
        let image = index.to_image().map_err(CachedDocumentError::Image)?;
        self.publish(key, DocumentEntry::new(declarations, image))
            .await?;
        Ok((index, CacheOutcome::Miss))
    }

    fn document_key(input: &InputFingerprint) -> CacheKey {
        CacheKey::derive(input, CachePurpose::Document)
    }

    /// Append `entry` to the pack, then keep the cache within its budget;
    /// its declarations back.
    async fn publish<E>(
        &self,
        key: CacheKey,
        entry: DocumentEntry,
    ) -> Result<VocabularyTable, CachedDocumentError<E>> {
        let (table, image, declarations) = entry
            .into_parts()
            .map_err(CachedDocumentError::Vocabulary)?;
        let pack = self.pack();
        let published = pack
            .append(key, &table, image.as_bytes())
            .await
            .map_err(CacheError::from)?;
        if pack.wasteful().await.map_err(CacheError::from)? {
            pack.compact(&Default::default())
                .await
                .map_err(CacheError::from)?;
        }
        self.evict_except(Published::Record(key), published).await?;
        Ok(declarations)
    }
}
