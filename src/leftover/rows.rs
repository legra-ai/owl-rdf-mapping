//! The scanned triples of one read, kept on disk in scan order.
use std::io::SeekFrom;
use std::path::PathBuf;

use async_fs_io::{AsyncFile, FsError};

/// An append-only log of encoded triples in an anonymous spool file, which
/// the operating system removes when the log is dropped.
///
/// The document scan appends every triple once. Only the rows that turn
/// out to be left over are read back, each by its offset: a document that
/// maps completely never reads its log.
pub(super) struct RowLog {
    directory: PathBuf,
    /// Opened at the first write.
    file: Option<AsyncFile>,
    // bounded: `BUFFER` bytes plus the frame that filled it, then written.
    pending: Vec<u8>,
    /// Bytes already written to the file.
    written: u64,
}

impl RowLog {
    /// Bytes gathered before a write.
    const BUFFER: usize = 64 << 10;

    pub(super) const fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            file: None,
            pending: Vec::new(),
            written: 0,
        }
    }

    /// Append `frame`; the offset it starts at.
    pub(super) async fn append(&mut self, frame: &[u8]) -> Result<u64, FsError> {
        let offset = self.written + self.pending.len() as u64;
        self.pending.extend_from_slice(frame);
        if self.pending.len() >= Self::BUFFER {
            self.write_pending().await?;
        }
        Ok(offset)
    }

    /// The `len` bytes appended at `offset`.
    pub(super) async fn read(&mut self, offset: u64, len: u32) -> Result<Vec<u8>, FsError> {
        if !self.pending.is_empty() {
            self.write_pending().await?;
        }
        // bounded: one frame, a row the backend held to `max_term_bytes`.
        let mut frame = vec![0; len as usize];
        if let Some(file) = self.file.as_mut() {
            file.seek(SeekFrom::Start(offset)).await?;
            file.read_exact(&mut frame).await?;
        }
        Ok(frame)
    }

    async fn write_pending(&mut self) -> Result<(), FsError> {
        if self.file.is_none() {
            self.file = Some(AsyncFile::anonymous(&self.directory).await?);
        }
        let file = self.file.as_mut().expect("opened above");
        file.seek(SeekFrom::Start(self.written)).await?;
        file.write_all(&self.pending).await?;
        file.flush().await?;
        self.written += self.pending.len() as u64;
        self.pending.clear();
        Ok(())
    }
}
