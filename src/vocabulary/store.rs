//! Persistence of a vocabulary table.
//!
//! Layout: magic (8) | entries u64 | entry* (kinds u8 | len u32 | IRI UTF-8)
//! | BLAKE3 digest (32) of everything before it.
//!
//! A table is derived data, like a run file: it is not synced. A table a
//! crash left torn fails its digest (or ends early) and is collected again.
//! The table is held in memory anyway, so its image is built and checked in
//! memory and moved to and from its file in one blocking job each.
use std::path::Path;

use super::digest::{DigestReader, DigestWriter};
use super::{VocabularyError, VocabularyTable};
use crate::DeclaredKinds;
use crate::cache::EntryFile;

const MAGIC: [u8; 8] = *b"ORMVOC2\0";
/// Longest stored IRI accepted when loading.
const MAX_IRI_BYTES: u32 = 1 << 20;

impl VocabularyTable {
    /// Write the table to `path` under a unique temporary name and rename it
    /// into place; the bytes stored.
    ///
    /// # Errors
    /// Returns filesystem failures.
    pub async fn store(&self, path: &Path) -> Result<u64, VocabularyError> {
        let image = self.image()?;
        let stored = image.len() as u64;
        EntryFile::new(path).publish(image).await?;
        Ok(stored)
    }

    pub(crate) fn image(&self) -> Result<Vec<u8>, VocabularyError> {
        let mut image = DigestWriter::new();
        image.write(&MAGIC);
        image.write(&(self.len() as u64).to_le_bytes());
        for (entity, kinds) in self.entries() {
            let bytes = entity.as_bytes();
            let len = u32::try_from(bytes.len())
                .map_err(|_| VocabularyError::Corrupt("IRI longer than 4 GiB"))?;
            image.write(&[kinds.bits()]);
            image.write(&len.to_le_bytes());
            image.write(bytes);
        }
        Ok(image.finish())
    }

    /// Load a table stored by [`Self::store`].
    ///
    /// # Errors
    /// Returns filesystem failures or [`VocabularyError::Corrupt`].
    pub async fn load(path: &Path) -> Result<Self, VocabularyError> {
        Self::load_if_exists(path)
            .await?
            .ok_or(VocabularyError::Corrupt("no vocabulary table"))
    }

    /// Load a table stored by [`Self::store`], or `None` when `path` holds
    /// none. Reading it is the lookup: no separate existence check.
    ///
    /// # Errors
    /// Returns filesystem failures or [`VocabularyError::Corrupt`].
    pub async fn load_if_exists(path: &Path) -> Result<Option<Self>, VocabularyError> {
        match EntryFile::new(path).read().await? {
            Some(image) => Ok(Some(Self::from_image(&image)?)),
            None => Ok(None),
        }
    }

    /// Read a table from its checked image. The digest vouches for every
    /// stored IRI, so each is kept as text without parsing it again.
    pub(crate) fn from_image(image: &[u8]) -> Result<Self, VocabularyError> {
        let mut image = DigestReader::open(image)?;
        if image.array::<8>()? != MAGIC {
            return Err(VocabularyError::Corrupt("not a vocabulary table"));
        }
        let mut table = Self::new();
        for _ in 0..u64::from_le_bytes(image.array()?) {
            let [kinds, length @ ..] = image.array::<5>()?;
            let len = u32::from_le_bytes(length);
            if len > MAX_IRI_BYTES {
                return Err(VocabularyError::Corrupt("IRI length"));
            }
            let text = std::str::from_utf8(image.take(len as usize)?)
                .map_err(|_| VocabularyError::Corrupt("IRI is not UTF-8"))?;
            table.declare_text(text, DeclaredKinds::from_bits(kinds));
        }
        if !image.is_done() {
            return Err(VocabularyError::Corrupt("bytes after the last entry"));
        }
        Ok(table)
    }
}
