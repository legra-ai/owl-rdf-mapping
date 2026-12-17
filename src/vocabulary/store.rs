//! Streaming persistence of a vocabulary table.
//!
//! Layout: magic (8) | entries u64 | entry* (kinds u8 | len u32 | IRI UTF-8)
//! | BLAKE3 digest (32) of everything before it.
//!
//! A table is derived data, like a run file: it is not synced. A table a
//! crash left torn fails its digest (or ends early) and is collected again.
use std::path::Path;

use async_fs_io::AsyncFile;
use iri_rfc3987::Iri;
use tokio::io::BufWriter;

use super::digest::{DigestReader, DigestWriter};
use super::{VocabularyError, VocabularyTable};
use crate::DeclaredKinds;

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
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(format!(".{}.partial", uuid::Uuid::new_v4()));
        let partial = path.with_file_name(name);
        let written = match self.write(&partial).await {
            Ok(written) => written,
            Err(error) => {
                async_fs_io::remove_if_exists(&partial).await?;
                return Err(error);
            }
        };
        async_fs_io::rename(&partial, path).await?;
        Ok(written)
    }

    async fn write(&self, path: &Path) -> Result<u64, VocabularyError> {
        let mut file = DigestWriter::new(BufWriter::with_capacity(
            1 << 16,
            AsyncFile::create_new(path).await?,
        ));
        file.write(&MAGIC).await?;
        file.write(&(self.len() as u64).to_le_bytes()).await?;
        for (entity, kinds) in self.entries() {
            let bytes = entity.as_bytes();
            let len = u32::try_from(bytes.len())
                .map_err(|_| VocabularyError::Corrupt("IRI longer than 4 GiB"))?;
            file.write(&[kinds.bits()]).await?;
            file.write(&len.to_le_bytes()).await?;
            file.write(bytes).await?;
        }
        file.finish().await
    }

    /// Load a table stored by [`Self::store`].
    ///
    /// # Errors
    /// Returns filesystem failures or [`VocabularyError::Corrupt`].
    pub async fn load(path: &Path) -> Result<Self, VocabularyError> {
        Self::read(AsyncFile::open(path).await?).await
    }

    /// Load a table stored by [`Self::store`], or `None` when `path` holds
    /// none. Opening it is the lookup: no separate existence check.
    ///
    /// # Errors
    /// Returns filesystem failures or [`VocabularyError::Corrupt`].
    pub async fn load_if_exists(path: &Path) -> Result<Option<Self>, VocabularyError> {
        match AsyncFile::open_if_exists(path).await? {
            Some(file) => Ok(Some(Self::read(file).await?)),
            None => Ok(None),
        }
    }

    async fn read(file: AsyncFile) -> Result<Self, VocabularyError> {
        // One blocking job reads the whole table, which is retained anyway.
        let bytes = file
            .with_blocking_io(|file| {
                let len = usize::try_from(file.metadata()?.len()).unwrap_or(usize::MAX);
                file.read_bounded(len)
            })
            .await?;
        let mut file = DigestReader::new(bytes.as_slice());
        let mut magic = [0; 8];
        file.read(&mut magic).await?;
        if magic != MAGIC {
            return Err(VocabularyError::Corrupt("not a vocabulary table"));
        }
        let mut count = [0; 8];
        file.read(&mut count).await?;
        let mut table = Self::new();
        let mut bytes = Vec::new();
        for _ in 0..u64::from_le_bytes(count) {
            let mut head = [0; 5];
            file.read(&mut head).await?;
            let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]);
            if len > MAX_IRI_BYTES {
                return Err(VocabularyError::Corrupt("IRI length"));
            }
            bytes.resize(len as usize, 0);
            file.read(&mut bytes).await?;
            let text = String::from_utf8(std::mem::take(&mut bytes))
                .map_err(|_| VocabularyError::Corrupt("IRI is not UTF-8"))?;
            let entity = Iri::parse_owned(text).map_err(|_| VocabularyError::Corrupt("IRI"))?;
            table.declare(&entity, DeclaredKinds::from_bits(head[0]));
        }
        file.verify().await?;
        Ok(table)
    }
}
