//! Appends sorted keys to a run file and seals it with its sparse index.
use std::path::Path;

use async_fs_io::AsyncFile;
use tokio::io::{AsyncWriteExt, BufWriter};

use super::format::{self, Footer, IndexFormatVersion, SPARSE_STRIDE};
use crate::index::{GovernedIndexError, IndexKey};

/// Writes one run file. Keys must arrive in ascending order without repeats.
pub(crate) struct RunWriter {
    file: BufWriter<AsyncFile>,
    offset: u64,
    records: u64,
    // bounded: one sample per SPARSE_STRIDE records, the sparse index itself;
    // spilled to the file tail as soon as the records end.
    samples: Vec<(u64, Vec<u8>)>,
    last: Option<IndexKey>,
    digest: blake3::Hasher,
}

impl RunWriter {
    /// Create `path` (which must not exist) and write the header.
    pub(crate) async fn create(path: &Path) -> Result<Self, GovernedIndexError> {
        let file = BufWriter::with_capacity(1 << 16, AsyncFile::create_new(path).await?);
        let mut writer = Self {
            file,
            offset: 0,
            records: 0,
            samples: Vec::new(),
            last: None,
            digest: blake3::Hasher::new(),
        };
        writer.write(&IndexFormatVersion::CURRENT.header()).await?;
        Ok(writer)
    }

    /// Write `bytes` into the digested body.
    async fn write(&mut self, bytes: &[u8]) -> Result<(), GovernedIndexError> {
        self.digest.update(bytes);
        self.file
            .write_all(bytes)
            .await
            .map_err(GovernedIndexError::Write)?;
        self.offset += bytes.len() as u64;
        Ok(())
    }

    /// Append the next key in sort order; a repeat of the previous key is dropped.
    pub(crate) async fn append(&mut self, key: IndexKey) -> Result<(), GovernedIndexError> {
        if let Some(last) = &self.last {
            match last.cmp(&key) {
                std::cmp::Ordering::Equal => return Ok(()),
                std::cmp::Ordering::Greater => return Err(GovernedIndexError::Unsorted),
                std::cmp::Ordering::Less => {}
            }
        }
        let bytes = format::encode(&key)?;
        if self.records.is_multiple_of(SPARSE_STRIDE) {
            self.samples.push((self.offset, bytes.clone()));
        }
        self.write(&bytes).await?;
        self.records += 1;
        self.last = Some(key);
        Ok(())
    }

    /// Write the sparse index and the digest-bearing footer, then flush.
    /// The run is not synced: it is derived data, and the footer digest
    /// lets a reader reject a run a crash left torn.
    pub(crate) async fn finish(mut self) -> Result<(), GovernedIndexError> {
        let (records_end, samples) = (self.offset, self.samples.len() as u64);
        for (offset, bytes) in std::mem::take(&mut self.samples) {
            self.write(&offset.to_le_bytes()).await?;
            self.write(&bytes).await?;
        }
        let footer = Footer {
            records_end,
            samples,
            records: self.records,
            digest: *self.digest.finalize().as_bytes(),
        };
        self.file
            .write_all(&footer.bytes())
            .await
            .map_err(GovernedIndexError::Write)?;
        self.file.flush().await.map_err(GovernedIndexError::Write)
    }
}
