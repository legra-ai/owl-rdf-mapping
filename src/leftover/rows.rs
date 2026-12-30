//! The scanned triples of one read, kept on disk in scan order.
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sort_governor::{ReplayCursor, ReplayStep, ReplayWriter, SorterError};

/// One record of the log's file: [`RowLog::PIECE`] bytes of rows.
#[derive(Serialize, Deserialize)]
struct Piece(
    // bounded: `RowLog::PIECE` bytes.
    #[serde(with = "serde_bytes")] Vec<u8>,
);

/// Where the reader of the log's file is.
struct Reading {
    cursor: ReplayCursor<Piece>,
    /// The piece `cursor` serves next.
    next: u64,
    /// The latest piece served, which is the one before `next`.
    piece: Option<Piece>,
}

impl Reading {
    /// Piece `index` of the file. The file is read forward; a piece before
    /// the latest one starts it again.
    async fn piece(&mut self, index: u64) -> Result<&[u8], SorterError> {
        if self.piece.is_none() || index + 1 != self.next {
            self.piece = None;
            if index < self.next {
                self.cursor.rewind();
                self.next = 0;
            }
            while self.next <= index {
                let ReplayStep::Item(piece) = self.cursor.next_committed().await? else {
                    return Err(RowLog::absent());
                };
                self.next += 1;
                if self.next > index {
                    self.piece = Some(piece);
                }
            }
        }
        self.piece
            .as_ref()
            .map(|piece| piece.0.as_slice())
            .ok_or_else(RowLog::absent)
    }
}

/// An append-only log of encoded triples in an encrypted temporary file.
///
/// The document scan appends every triple once. Only the rows that turn
/// out to be left over are read back, each by its offset: a document that
/// maps completely never reads its log. The rows follow each other as one
/// row of bytes, cut into pieces of [`Self::PIECE`] bytes, and each full
/// piece is one record of a [`ReplayWriter`], which encrypts it and checks
/// it when it is read. A log that never fills a piece has no file.
pub(super) struct RowLog {
    /// Creates its file at the first piece.
    file: ReplayWriter<Piece>,
    // bounded: less than `PIECE` bytes between calls.
    pending: Vec<u8>,
    /// Pieces already written to the file.
    written: u64,
    /// Opened at the first row read from the file.
    reading: Option<Reading>,
    /// Whether the log can be used. Cleared before a piece is written and
    /// set again after it, so a failed or cancelled write leaves it cleared.
    usable: bool,
}

impl RowLog {
    /// Bytes of one record. Each record opens the file once, which costs
    /// more than its encryption: a record of 64 KiB makes a pass over the
    /// log take more than twice the work.
    pub(super) const PIECE: usize = 256 << 10;
    /// The most memory one operation on the file takes beside the pieces
    /// held here: the piece, its encoding and the buffers of the file,
    /// about three pieces, with room for long paths.
    const FILE_MEMORY: u64 = 1024 << 10;

    pub(super) fn new(directory: PathBuf) -> Self {
        Self {
            file: ReplayWriter::with_temp_dir(&directory, Self::FILE_MEMORY),
            pending: Vec::new(),
            written: 0,
            reading: None,
            usable: true,
        }
    }

    fn absent() -> SorterError {
        SorterError::Decode("the row log ends before the row asked for".to_owned())
    }

    const fn check_usable(&self) -> Result<(), SorterError> {
        if self.usable {
            Ok(())
        } else {
            Err(SorterError::SessionFailed)
        }
    }

    /// Append `row`; the offset it starts at. Rows can be appended after
    /// others were read, and are then read like them.
    ///
    /// After an error, or when the returned future is dropped before it is
    /// done, the log refuses all further use but [`Self::close`].
    pub(super) async fn append(&mut self, mut row: &[u8]) -> Result<u64, SorterError> {
        self.check_usable()?;
        let offset = self.written * Self::PIECE as u64 + self.pending.len() as u64;
        while let Some((fits, rest)) = row.split_at_checked(Self::PIECE - self.pending.len()) {
            self.gather(fits);
            self.usable = false;
            self.write_pending().await?;
            self.usable = true;
            row = rest;
        }
        self.gather(row);
        Ok(offset)
    }

    /// Add `bytes`, which fit in the piece, to the pending ones. The buffer
    /// grows by doubling, but never past the piece.
    fn gather(&mut self, bytes: &[u8]) {
        let needed = self.pending.len() + bytes.len();
        if needed > self.pending.capacity() {
            let capacity = needed.max(self.pending.capacity() * 2).min(Self::PIECE);
            self.pending.reserve_exact(capacity - self.pending.len());
        }
        self.pending.extend_from_slice(bytes);
    }

    async fn write_pending(&mut self) -> Result<(), SorterError> {
        let piece = Piece(std::mem::take(&mut self.pending));
        let retained = std::mem::size_of::<Piece>() + piece.0.capacity();
        self.file.append_with_size(piece, retained).await?;
        self.written += 1;
        Ok(())
    }

    /// The `len` bytes appended at `offset`. Rows read in the order they
    /// were appended take one read of the file, whatever lies between them.
    pub(super) async fn read(&mut self, offset: u64, len: u32) -> Result<Vec<u8>, SorterError> {
        self.check_usable()?;
        let len = len as usize;
        // bounded: one row, which the backend held to `max_term_bytes`.
        let mut row = Vec::with_capacity(len);
        let mut index = offset / Self::PIECE as u64;
        let mut start = (offset % Self::PIECE as u64) as usize;
        while row.len() < len {
            let piece = self.piece(index).await?;
            let end = piece.len().min(start + len - row.len());
            let part = piece.get(start..end).filter(|part| !part.is_empty());
            row.extend_from_slice(part.ok_or_else(Self::absent)?);
            index += 1;
            start = 0;
        }
        Ok(row)
    }

    async fn piece(&mut self, index: u64) -> Result<&[u8], SorterError> {
        if index == self.written {
            return Ok(&self.pending);
        }
        if index > self.written {
            return Err(Self::absent());
        }
        let reading = match &mut self.reading {
            Some(reading) => reading,
            reading => reading.insert(Reading {
                cursor: self.file.prefix_cursor()?,
                next: 0,
                piece: None,
            }),
        };
        reading.piece(index).await
    }

    /// Remove the file now. The log refuses further use; closing it again
    /// does nothing. A log dropped without this removes its file from a
    /// task on the runtime it is dropped in.
    pub(super) async fn close(&mut self) -> Result<(), SorterError> {
        self.usable = false;
        self.reading = None;
        self.pending = Vec::new();
        self.file.abort().await
    }
}
