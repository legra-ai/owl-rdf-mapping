//! One cache file per in-memory document: its declaration table and the
//! image of its in-memory index.
//!
//! Layout: in-memory index image | declaration table image | declarations
//! length u64 | magic (8). Each image carries its own digest, so a section
//! is checked only when it is read: collecting declarations reads only the
//! trailer and the table, never the index. The table is appended to the
//! index image in place, so publishing copies neither.
use std::future::Future;

use super::entry_file::{EntryFile, Tail};
use super::{CacheError, CacheKey, CacheOutcome, CachePurpose, IndexCache, InputFingerprint};
use crate::index::{IndexCodecError, MemoryIndexImage, MemoryQuadIndex};
use crate::vocabulary::{VocabularyError, VocabularyTable};

const MAGIC: [u8; 8] = *b"ORMDOC1\0";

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

    /// The stored bytes, and the declarations back.
    fn into_bytes(self) -> Result<(Vec<u8>, VocabularyTable), VocabularyError> {
        let declarations = self.declarations.image()?;
        let mut bytes = self.image.into_bytes();
        bytes.reserve_exact(declarations.len() + TRAILER_BYTES);
        bytes.extend_from_slice(&declarations);
        bytes.extend_from_slice(&(declarations.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&MAGIC);
        Ok((bytes, self.declarations))
    }
}

/// The declarations length and the magic that end an entry.
const TRAILER_BYTES: usize = 16;

/// Where an entry of `len` bytes ending in `trailer` holds its
/// declarations, or `None` when it is not an entry.
fn declarations_span(len: usize, trailer: [u8; TRAILER_BYTES]) -> Option<std::ops::Range<usize>> {
    let (length, magic) = trailer.split_at(8);
    if magic != MAGIC {
        return None;
    }
    let length = usize::try_from(u64::from_le_bytes(length.try_into().ok()?)).ok()?;
    let end = len.checked_sub(TRAILER_BYTES)?;
    Some(end.checked_sub(length)?..end)
}

/// The sections of a stored entry; each is checked when read.
struct StoredDocument {
    bytes: Vec<u8>,
    declarations: std::ops::Range<usize>,
}

impl StoredDocument {
    /// Split a stored entry, or `None` when it is not one.
    fn split(bytes: Vec<u8>) -> Option<Self> {
        let trailer = bytes.last_chunk::<TRAILER_BYTES>()?;
        let declarations = declarations_span(bytes.len(), *trailer)?;
        Some(Self {
            bytes,
            declarations,
        })
    }

    fn index(&self) -> Option<MemoryQuadIndex> {
        MemoryQuadIndex::from_image(&self.bytes[..self.declarations.start]).ok()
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
        let file = self.document_file(input);
        match file
            .read_tail(declarations_span)
            .await
            .map_err(CacheError::from)?
        {
            Tail::Absent => {}
            Tail::Read(image) => match VocabularyTable::from_image(&image) {
                Ok(declarations) => return Ok((declarations, CacheOutcome::Hit)),
                Err(_) => file.remove().await.map_err(CacheError::from)?,
            },
            Tail::Foreign => file.remove().await.map_err(CacheError::from)?,
        }
        let entry = build().await.map_err(CachedDocumentError::Build)?;
        Ok((self.publish(&file, entry).await?, CacheOutcome::Miss))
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
        let file = self.document_file(input);
        if let Some(stored) = self.stored(&file).await? {
            if let Some(index) = stored.index() {
                return Ok((index, CacheOutcome::Hit));
            }
            file.remove().await.map_err(CacheError::from)?;
        }
        let (index, declarations) = build().await.map_err(CachedDocumentError::Build)?;
        let image = index.to_image().map_err(CachedDocumentError::Image)?;
        self.publish(&file, DocumentEntry::new(declarations, image))
            .await?;
        Ok((index, CacheOutcome::Miss))
    }

    fn document_file(&self, input: &InputFingerprint) -> EntryFile {
        let key = CacheKey::derive(input, CachePurpose::Document);
        EntryFile::new(&self.path(key, CachePurpose::Document))
    }

    /// The stored entry, `None` when absent; an entry that is not one is
    /// removed and reported absent.
    async fn stored(&self, file: &EntryFile) -> Result<Option<StoredDocument>, CacheError> {
        let Some(bytes) = file.read().await? else {
            return Ok(None);
        };
        match StoredDocument::split(bytes) {
            Some(stored) => Ok(Some(stored)),
            None => {
                file.remove().await?;
                Ok(None)
            }
        }
    }

    /// Publish `entry`; its declarations back.
    async fn publish<E>(
        &self,
        file: &EntryFile,
        entry: DocumentEntry,
    ) -> Result<VocabularyTable, CachedDocumentError<E>> {
        let (bytes, declarations) = entry
            .into_bytes()
            .map_err(CachedDocumentError::Vocabulary)?;
        let published = bytes.len() as u64;
        file.publish(bytes).await.map_err(CacheError::from)?;
        self.evict(file.path(), published).await?;
        Ok(declarations)
    }
}
