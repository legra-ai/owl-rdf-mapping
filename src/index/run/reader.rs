//! Opens a sealed run file and serves ordered ranges from it.
use std::cmp::Ordering;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use async_fs_io::AsyncFile;
use futures_core::Stream;
use futures_util::stream;

use super::cursor::RecordCursor;
use super::format::{FOOTER_LEN, Footer, HEADER_LEN, IndexFormatVersion};
use crate::index::{GovernedIndexError, IndexKey};

/// An ordered stream of keys read from a run file.
pub(crate) type KeyStream =
    Pin<Box<dyn Stream<Item = Result<IndexKey, GovernedIndexError>> + Send>>;

/// A sealed run file with its sparse index loaded.
#[derive(Debug)]
pub(crate) struct RunFile {
    path: PathBuf,
    footer: Footer,
    // bounded: one key per SPARSE_STRIDE records, the documented sparse index.
    samples: Arc<[(u64, IndexKey)]>,
}

impl RunFile {
    /// Check that the `body` bytes before the footer hash to `digest`.
    async fn verify(
        file: &mut AsyncFile,
        body: u64,
        digest: &[u8; 32],
    ) -> Result<(), GovernedIndexError> {
        file.seek(SeekFrom::Start(0)).await?;
        let mut hasher = blake3::Hasher::new();
        let mut buffer = vec![0; 1 << 16];
        let mut remaining = body;
        while remaining > 0 {
            let want = usize::try_from(remaining.min(buffer.len() as u64)).unwrap_or(buffer.len());
            file.read_exact(&mut buffer[..want]).await?;
            hasher.update(&buffer[..want]);
            remaining -= want as u64;
        }
        if hasher.finalize().as_bytes() != digest {
            return Err(GovernedIndexError::Corrupt("run digest"));
        }
        Ok(())
    }

    /// Open and validate a run file of the current format.
    pub(crate) async fn open(path: &Path) -> Result<Self, GovernedIndexError> {
        let mut file = AsyncFile::open(path).await?;
        let len = file.metadata().await?.len();
        if len < HEADER_LEN + FOOTER_LEN {
            return Err(GovernedIndexError::Corrupt("run file truncated"));
        }
        let mut header = [0; HEADER_LEN as usize];
        file.read_exact(&mut header).await?;
        if header != IndexFormatVersion::CURRENT.header() {
            return Err(GovernedIndexError::Corrupt("run file of another format"));
        }
        file.seek(SeekFrom::Start(len - FOOTER_LEN)).await?;
        let mut tail = [0; FOOTER_LEN as usize];
        file.read_exact(&mut tail).await?;
        let footer = Footer::parse(&tail).ok_or(GovernedIndexError::Corrupt("run footer"))?;
        Self::verify(&mut file, len - FOOTER_LEN, &footer.digest).await?;
        if footer.records_end < HEADER_LEN || footer.records_end > len - FOOTER_LEN {
            return Err(GovernedIndexError::Corrupt("run footer offsets"));
        }
        let mut cursor = RecordCursor::open(path, footer.records_end, len - FOOTER_LEN).await?;
        // bounded: footer.samples is one per SPARSE_STRIDE records.
        let mut samples = Vec::new();
        for _ in 0..footer.samples {
            samples.push(cursor.sample().await?);
        }
        Ok(Self {
            path: path.to_owned(),
            footer,
            samples: samples.into(),
        })
    }

    /// Number of stored records.
    pub(crate) fn records(&self) -> u64 {
        self.footer.records
    }

    /// File path of the run.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Stream every record.
    pub(crate) fn all(&self) -> KeyStream {
        self.range(Arc::new(|_: &IndexKey| Ordering::Equal))
    }

    /// Stream the contiguous records for which `order` is `Equal`; `order`
    /// must be monotone over the sort order (`Less` before, `Greater` after).
    pub(crate) fn range(
        &self,
        order: Arc<dyn Fn(&IndexKey) -> Ordering + Send + Sync>,
    ) -> KeyStream {
        let start = self.start(order.as_ref());
        let state = (
            None::<RecordCursor>,
            self.path.clone(),
            start,
            self.footer.records_end,
            order,
        );
        Box::pin(stream::try_unfold(
            state,
            |(cursor, path, start, end, order)| async move {
                let mut cursor = match cursor {
                    Some(cursor) => cursor,
                    None => RecordCursor::open(&path, start, end).await?,
                };
                loop {
                    let Some(key) = cursor.next().await? else {
                        return Ok(None);
                    };
                    match order(&key) {
                        Ordering::Less => {}
                        Ordering::Equal => {
                            return Ok(Some((key, (Some(cursor), path, start, end, order))));
                        }
                        Ordering::Greater => return Ok(None),
                    }
                }
            },
        ))
    }

    /// Offset of the last sample sorting before the range, or the first record.
    fn start(&self, order: &(dyn Fn(&IndexKey) -> Ordering + Send + Sync)) -> u64 {
        let after = self.samples.partition_point(|(_, key)| order(key).is_lt());
        after
            .checked_sub(1)
            .map_or(HEADER_LEN, |at| self.samples[at].0)
    }
}
