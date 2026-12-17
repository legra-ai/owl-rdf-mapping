//! Opens a sealed run file and serves ordered ranges from it.
use std::cmp::Ordering;
use std::io::SeekFrom;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use async_fs_io::AsyncFile;
use futures_core::Stream;
use futures_util::{TryStreamExt, stream};

use super::cursor::RecordCursor;
use super::format::{FOOTER_LEN, Footer, HEADER_LEN, IndexFormatVersion, SPARSE_STRIDE};
use crate::index::{GovernedIndexError, IndexKey};

/// An ordered stream of keys read from a run file.
pub(crate) type KeyStream =
    Pin<Box<dyn Stream<Item = Result<IndexKey, GovernedIndexError>> + Send>>;

/// An ordered stream of keys with their record ordinals.
pub(crate) type NumberedKeyStream =
    Pin<Box<dyn Stream<Item = Result<(u64, IndexKey), GovernedIndexError>> + Send>>;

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
        Box::pin(self.numbered(order).map_ok(|(_, key)| key))
    }

    /// [`Self::range`] with each record's ordinal: its position among all
    /// records. A sample is stored every `SPARSE_STRIDE` records, so a seek
    /// starting at sample `k` starts counting at `k * SPARSE_STRIDE`.
    pub(crate) fn numbered(
        &self,
        order: Arc<dyn Fn(&IndexKey) -> Ordering + Send + Sync>,
    ) -> NumberedKeyStream {
        let (start, first) = self.start(order.as_ref());
        let state = (
            None::<RecordCursor>,
            self.path.clone(),
            start,
            self.footer.records_end,
            order,
            first,
        );
        Box::pin(stream::try_unfold(
            state,
            |(cursor, path, start, end, order, mut ordinal)| async move {
                let mut cursor = match cursor {
                    Some(cursor) => cursor,
                    None => RecordCursor::open(&path, start, end).await?,
                };
                loop {
                    let Some(key) = cursor.next().await? else {
                        return Ok(None);
                    };
                    let at = ordinal;
                    ordinal += 1;
                    match order(&key) {
                        Ordering::Less => {}
                        Ordering::Equal => {
                            let state = (Some(cursor), path, start, end, order, ordinal);
                            return Ok(Some(((at, key), state)));
                        }
                        Ordering::Greater => return Ok(None),
                    }
                }
            },
        ))
    }

    /// The ordinals of the contiguous records for which `order` is
    /// `Equal`; `order` must be monotone over the sort order.
    pub(crate) async fn ordinals(
        &self,
        order: impl Fn(&IndexKey) -> Ordering + Send + Sync + Clone + 'static,
    ) -> Result<Range<u64>, GovernedIndexError> {
        let within = order.clone();
        let Some((start, _)) = self.numbered(Arc::new(within)).try_next().await? else {
            return Ok(0..0);
        };
        let past = move |key: &IndexKey| match order(key) {
            Ordering::Greater => Ordering::Equal,
            _ => Ordering::Less,
        };
        let end = self.numbered(Arc::new(past)).try_next().await?;
        Ok(start..end.map_or(self.records(), |(end, _)| end))
    }

    /// The record at `ordinal`: a seek to the sample before it, then at
    /// most `SPARSE_STRIDE` records forward.
    pub(crate) async fn key_at(
        &self,
        ordinal: u64,
    ) -> Result<Option<IndexKey>, GovernedIndexError> {
        if ordinal >= self.records() {
            return Ok(None);
        }
        // Sample `k` is stored at record `k * SPARSE_STRIDE`.
        let last = self.samples.len().checked_sub(1);
        let sample = usize::try_from(ordinal / SPARSE_STRIDE)
            .ok()
            .zip(last)
            .map(|(sample, last)| sample.min(last));
        let (offset, mut at) = sample.map_or((HEADER_LEN, 0), |sample| {
            (self.samples[sample].0, sample as u64 * SPARSE_STRIDE)
        });
        let mut cursor = RecordCursor::open(&self.path, offset, self.footer.records_end).await?;
        while let Some(key) = cursor.next().await? {
            if at == ordinal {
                return Ok(Some(key));
            }
            at += 1;
        }
        Ok(None)
    }

    /// Offset and ordinal of the last sample sorting before the range, or
    /// of the first record.
    fn start(&self, order: &(dyn Fn(&IndexKey) -> Ordering + Send + Sync)) -> (u64, u64) {
        let after = self.samples.partition_point(|(_, key)| order(key).is_lt());
        after.checked_sub(1).map_or((HEADER_LEN, 0), |at| {
            (self.samples[at].0, at as u64 * SPARSE_STRIDE)
        })
    }
}
