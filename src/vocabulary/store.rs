//! Streaming persistence of a vocabulary table.
//!
//! Layout: magic (8) | entries u64 | entry* (kinds u8 | len u32 | IRI UTF-8).
use std::path::Path;

use async_fs_io::AsyncFile;
use iri_rfc3987::Iri;
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader, BufWriter};

use super::{VocabularyError, VocabularyTable};
use crate::DeclaredKinds;

const MAGIC: [u8; 8] = *b"ORMVOC1\0";
/// Longest stored IRI accepted when loading.
const MAX_IRI_BYTES: u32 = 1 << 20;

impl VocabularyTable {
    /// Write the table to `path` under a unique temporary name, sync it and
    /// rename it into place.
    ///
    /// # Errors
    /// Returns filesystem failures.
    pub async fn store(&self, path: &Path) -> Result<(), VocabularyError> {
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(format!(".{}.partial", uuid::Uuid::new_v4()));
        let partial = path.with_file_name(name);
        let written = self.write(&partial).await;
        if let Err(error) = written {
            async_fs_io::remove_if_exists(&partial).await?;
            return Err(error);
        }
        async_fs_io::rename(&partial, path).await?;
        Ok(())
    }

    async fn write(&self, path: &Path) -> Result<(), VocabularyError> {
        let mut file = BufWriter::with_capacity(1 << 16, AsyncFile::create_new(path).await?);
        let write = VocabularyError::Write;
        file.write_all(&MAGIC).await.map_err(write)?;
        file.write_all(&(self.len() as u64).to_le_bytes())
            .await
            .map_err(write)?;
        for (entity, kinds) in self.entries() {
            let bytes = entity.as_bytes();
            let len = u32::try_from(bytes.len())
                .map_err(|_| VocabularyError::Corrupt("IRI longer than 4 GiB"))?;
            file.write_all(&[kinds.bits()]).await.map_err(write)?;
            file.write_all(&len.to_le_bytes()).await.map_err(write)?;
            file.write_all(bytes).await.map_err(write)?;
        }
        file.flush().await.map_err(write)?;
        file.get_ref().sync_data().await?;
        Ok(())
    }

    /// Load a table stored by [`Self::store`].
    ///
    /// # Errors
    /// Returns filesystem failures or [`VocabularyError::Corrupt`].
    pub async fn load(path: &Path) -> Result<Self, VocabularyError> {
        let mut file = BufReader::with_capacity(1 << 16, AsyncFile::open(path).await?);
        let read = VocabularyError::Read;
        let mut magic = [0; 8];
        file.read_exact(&mut magic).await.map_err(read)?;
        if magic != MAGIC {
            return Err(VocabularyError::Corrupt("not a vocabulary table"));
        }
        let mut count = [0; 8];
        file.read_exact(&mut count).await.map_err(read)?;
        let mut table = Self::new();
        let mut bytes = Vec::new();
        for _ in 0..u64::from_le_bytes(count) {
            let mut head = [0; 5];
            file.read_exact(&mut head).await.map_err(read)?;
            let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]);
            if len > MAX_IRI_BYTES {
                return Err(VocabularyError::Corrupt("IRI length"));
            }
            bytes.resize(len as usize, 0);
            file.read_exact(&mut bytes).await.map_err(read)?;
            let text = String::from_utf8(std::mem::take(&mut bytes))
                .map_err(|_| VocabularyError::Corrupt("IRI is not UTF-8"))?;
            let entity = Iri::parse_owned(text).map_err(|_| VocabularyError::Corrupt("IRI"))?;
            table.declare(&entity, DeclaredKinds::from_bits(head[0]));
        }
        Ok(table)
    }
}
