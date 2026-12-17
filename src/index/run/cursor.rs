//! A forward record cursor over a byte range of a run file.
use std::io::SeekFrom;
use std::path::Path;

use async_fs_io::AsyncFile;
use tokio::io::{AsyncReadExt, BufReader};

use super::format::{self, MAX_RECORD_BYTES};
use crate::index::{GovernedIndexError, IndexKey};

/// Reads framed keys from `position` up to `end`, one at a time.
pub(super) struct RecordCursor {
    file: BufReader<AsyncFile>,
    position: u64,
    end: u64,
    buffer: Vec<u8>,
}

impl RecordCursor {
    pub(super) async fn open(
        path: &Path,
        position: u64,
        end: u64,
    ) -> Result<Self, GovernedIndexError> {
        let mut file = AsyncFile::open(path).await?;
        file.seek(SeekFrom::Start(position)).await?;
        Ok(Self {
            file: BufReader::with_capacity(1 << 16, file),
            position,
            end,
            buffer: Vec::new(),
        })
    }

    /// The next key, or `None` at the end of the range.
    pub(super) async fn next(&mut self) -> Result<Option<IndexKey>, GovernedIndexError> {
        if self.position >= self.end {
            return Ok(None);
        }
        let mut len = [0; 4];
        self.file
            .read_exact(&mut len)
            .await
            .map_err(GovernedIndexError::Read)?;
        let len = u32::from_le_bytes(len);
        if len > MAX_RECORD_BYTES || self.position + 4 + u64::from(len) > self.end {
            return Err(GovernedIndexError::Corrupt("record overruns its run"));
        }
        self.buffer.resize(len as usize, 0);
        self.file
            .read_exact(&mut self.buffer)
            .await
            .map_err(GovernedIndexError::Read)?;
        self.position += 4 + u64::from(len);
        Ok(Some(format::decode(&self.buffer)?))
    }

    /// Read one sample of the sparse index: its record offset and key.
    pub(super) async fn sample(&mut self) -> Result<(u64, IndexKey), GovernedIndexError> {
        let mut offset = [0; 8];
        self.file
            .read_exact(&mut offset)
            .await
            .map_err(GovernedIndexError::Read)?;
        self.position += 8;
        let key = self
            .next()
            .await?
            .ok_or(GovernedIndexError::Corrupt("sparse index truncated"))?;
        Ok((u64::from_le_bytes(offset), key))
    }
}
