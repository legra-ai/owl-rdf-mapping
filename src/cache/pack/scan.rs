//! Reading the record headers of a pack file once, when it is opened.
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use async_fs_io::{AsyncFile, BlockingFile, FsError, Operation};

use super::record::{HEADER_BYTES, PACK_MAGIC, RecordHeader};

/// One record found by a scan, at its offset in the pack.
#[derive(Debug, Clone, Copy)]
pub(super) struct Slot {
    pub(super) offset: u64,
    pub(super) header: RecordHeader,
}

impl Slot {
    /// Where the record ends.
    pub(super) fn end(&self) -> u64 {
        self.offset.saturating_add(self.header.record_len())
    }
}

/// What a scan of a pack file found.
#[derive(Debug)]
pub(super) enum Scan {
    /// No pack file exists.
    Absent,
    /// The file is not a pack: it is replaced.
    Foreign,
    /// The records up to `end`; bytes past it are a torn record.
    Records {
        // bounded: one slot per record; eviction keeps the pack within the
        // cache budget's entry bound.
        slots: Vec<Slot>,
        end: u64,
        len: u64,
    },
}

impl Scan {
    /// Read every record header of the pack at `path` in one blocking job,
    /// seeking from header to header without reading a section.
    pub(super) async fn of(path: &Path) -> Result<Self, FsError> {
        let Some(file) = AsyncFile::open_if_exists(path).await? else {
            return Ok(Self::Absent);
        };
        let path = path.to_owned();
        file.with_blocking_io(move |file| Self::headers(file, &path))
            .await
    }

    fn headers(file: &mut BlockingFile, path: &Path) -> Result<Self, FsError> {
        let failed = |error| FsError::io(Operation::Read, path, error);
        let len = file.metadata()?.len();
        let mut magic = [0; PACK_MAGIC.len()];
        if len < magic.len() as u64 {
            return Ok(Self::Foreign);
        }
        file.read_exact(&mut magic).map_err(failed)?;
        if magic != PACK_MAGIC {
            return Ok(Self::Foreign);
        }
        let mut slots = Vec::new();
        let mut offset = magic.len() as u64;
        let mut header = [0; HEADER_BYTES];
        while offset.saturating_add(HEADER_BYTES as u64) <= len {
            file.seek(SeekFrom::Start(offset)).map_err(failed)?;
            file.read_exact(&mut header).map_err(failed)?;
            let Some(decoded) = RecordHeader::decode(&header) else {
                break;
            };
            let slot = Slot {
                offset,
                header: decoded,
            };
            if slot.end() > len {
                break;
            }
            offset = slot.end();
            slots.push(slot);
        }
        Ok(Self::Records {
            slots,
            end: offset,
            len,
        })
    }
}
