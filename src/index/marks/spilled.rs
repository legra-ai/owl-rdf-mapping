//! Consumed bits in an unlinked spill file behind a bounded page cache.
use std::io::SeekFrom;
use std::path::Path;

use async_fs_io::AsyncFile;

use super::MarksError;
use crate::index::EntryOrdinal;

/// Bytes of one cached page of bits.
const PAGE_BYTES: u64 = 64 << 10;
/// Pages held at once: the cache never exceeds `MAX_PAGES * PAGE_BYTES`.
const MAX_PAGES: usize = 16;

/// One cached page.
#[derive(Debug)]
struct Page {
    number: u64,
    // bounded: PAGE_BYTES.
    bytes: Box<[u8]>,
    dirty: bool,
    used: u64,
}

/// A bit per entry in a spill file. The file is unlinked once both handles
/// are open, so it disappears with them however the mapping ends.
pub struct SpilledMarks {
    reader: AsyncFile,
    writer: AsyncFile,
    count: u64,
    bytes: u64,
    // bounded: at most MAX_PAGES pages.
    pages: Vec<Page>,
    clock: u64,
}

impl std::fmt::Debug for SpilledMarks {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SpilledMarks")
            .field("count", &self.count)
            .field("cached_pages", &self.pages.len())
            .finish_non_exhaustive()
    }
}

impl SpilledMarks {
    /// A zeroed spill file for `count` bits in `directory`.
    pub(super) async fn create(directory: &Path, count: u64) -> Result<Self, MarksError> {
        let path = directory.join(format!(".consumed-{}.marks", uuid::Uuid::new_v4()));
        let writer = AsyncFile::create_new(&path).await?;
        let bytes = count.div_ceil(8);
        let opened = async {
            writer.set_len(bytes).await?;
            AsyncFile::open(&path).await
        }
        .await;
        async_fs_io::remove_if_exists(&path).await?;
        Ok(Self {
            reader: opened?,
            writer,
            count,
            bytes,
            pages: Vec::new(),
            clock: 0,
        })
    }

    pub(super) async fn mark(&mut self, ordinal: EntryOrdinal) -> Result<(), MarksError> {
        let (page, byte, bit) = self.locate(ordinal)?;
        let page = self.page(page).await?;
        page.bytes[byte] |= 1 << bit;
        page.dirty = true;
        Ok(())
    }

    pub(super) async fn is_marked(&mut self, ordinal: EntryOrdinal) -> Result<bool, MarksError> {
        let (page, byte, bit) = self.locate(ordinal)?;
        Ok(self.page(page).await?.bytes[byte] & (1 << bit) != 0)
    }

    /// The first unmarked ordinal in `from..end`, one page at a time.
    pub(super) async fn next_unmarked(
        &mut self,
        from: u64,
        end: u64,
    ) -> Result<Option<EntryOrdinal>, MarksError> {
        if end > self.count {
            return Err(MarksError::OutOfRange {
                ordinal: end,
                count: self.count,
            });
        }
        let mut position = from;
        while position < end {
            let byte = position / 8;
            let page = self.page(byte / PAGE_BYTES).await?;
            // Below PAGE_BYTES, so it fits.
            let mut at = (byte % PAGE_BYTES) as usize;
            let mut bits = page.bytes[at] | ((1u8 << (position % 8)) - 1);
            loop {
                if bits != u8::MAX {
                    let found = (byte - (byte % PAGE_BYTES) + at as u64) * 8
                        + u64::from(bits.trailing_ones());
                    return Ok((found < end).then(|| EntryOrdinal::new(found)));
                }
                at += 1;
                if at == page.bytes.len() || (byte - byte % PAGE_BYTES + at as u64) * 8 >= end {
                    break;
                }
                bits = page.bytes[at];
            }
            position = (byte - byte % PAGE_BYTES + at as u64) * 8;
        }
        Ok(None)
    }

    fn locate(&self, ordinal: EntryOrdinal) -> Result<(u64, usize, u32), MarksError> {
        let position = ordinal.get();
        if position >= self.count {
            return Err(MarksError::OutOfRange {
                ordinal: position,
                count: self.count,
            });
        }
        let byte = position / 8;
        // Below PAGE_BYTES, so it fits.
        Ok((
            byte / PAGE_BYTES,
            (byte % PAGE_BYTES) as usize,
            (position % 8) as u32,
        ))
    }

    /// The cached page `number`, loaded after evicting the least recently
    /// used page when the cache is full.
    async fn page(&mut self, number: u64) -> Result<&mut Page, MarksError> {
        self.clock += 1;
        let clock = self.clock;
        if let Some(at) = self.pages.iter().position(|page| page.number == number) {
            self.pages[at].used = clock;
            return Ok(&mut self.pages[at]);
        }
        if self.pages.len() == MAX_PAGES {
            let oldest = (0..self.pages.len())
                .min_by_key(|at| self.pages[*at].used)
                .expect("the cache is full, so not empty");
            let evicted = self.pages.swap_remove(oldest);
            self.write_back(&evicted).await?;
        }
        let start = number * PAGE_BYTES;
        let len = PAGE_BYTES.min(self.bytes - start);
        // Below PAGE_BYTES, so it fits.
        let mut bytes = vec![0; len as usize].into_boxed_slice();
        self.reader.seek(SeekFrom::Start(start)).await?;
        self.reader.read_exact(&mut bytes).await?;
        self.pages.push(Page {
            number,
            bytes,
            dirty: false,
            used: clock,
        });
        Ok(self.pages.last_mut().expect("just pushed"))
    }

    async fn write_back(&mut self, page: &Page) -> Result<(), MarksError> {
        if page.dirty {
            self.writer
                .seek(SeekFrom::Start(page.number * PAGE_BYTES))
                .await?;
            self.writer.write_all(&page.bytes).await?;
            self.writer.flush().await?;
        }
        Ok(())
    }
}
