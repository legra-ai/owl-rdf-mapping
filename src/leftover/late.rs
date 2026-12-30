//! Consumed marks made after the document scan ended.
use serde::{Deserialize, Serialize};
use sort_governor::{ReplayStep, ReplayWriter, SorterError, SorterHandle};

use super::TripleIdentity;

/// One appended record of marks.
#[derive(Debug, Serialize, Deserialize)]
struct LateBatch(
    // bounded: at most `LateMarks::BATCH` identities.
    Vec<TripleIdentity>,
);

/// The marks made after the scan ended, in the order made: an append log
/// in the sort governor's scratch, replayed against each window of
/// left-over rows as it is loaded.
pub(super) struct LateMarks {
    /// Opened at the first full batch.
    log: Option<ReplayWriter<LateBatch>>,
    // bounded: at most `Self::BATCH` identities, then appended to the log.
    pending: Vec<TripleIdentity>,
}

impl LateMarks {
    /// Identities per appended record.
    const BATCH: usize = 512;

    pub(super) const fn new() -> Self {
        Self {
            log: None,
            pending: Vec::new(),
        }
    }

    /// Remember that the triple of `identity` was consumed.
    pub(super) async fn push(
        &mut self,
        sorter: &SorterHandle,
        identity: TripleIdentity,
    ) -> Result<(), SorterError> {
        self.pending.push(identity);
        if self.pending.len() < Self::BATCH {
            return Ok(());
        }
        if self.log.is_none() {
            self.log = Some(sorter.replay_writer().await?);
        }
        let log = self.log.as_mut().expect("opened above");
        let batch = LateBatch(std::mem::take(&mut self.pending));
        let retained = std::mem::size_of::<LateBatch>()
            + batch.0.capacity() * std::mem::size_of::<TripleIdentity>();
        log.append_with_size(batch, retained).await
    }

    /// Call `mark` with every identity remembered so far.
    pub(super) async fn replay(
        &self,
        mut mark: impl FnMut(TripleIdentity),
    ) -> Result<(), SorterError> {
        if let Some(log) = &self.log {
            let mut cursor = log.prefix_cursor()?;
            while let ReplayStep::Item(batch) = cursor.next_committed().await? {
                batch.0.into_iter().for_each(&mut mark);
            }
        }
        self.pending.iter().copied().for_each(mark);
        Ok(())
    }

    /// Remove the log's file now; no more marks can be made.
    pub(super) async fn close(&mut self) -> Result<(), SorterError> {
        match &mut self.log {
            Some(log) => log.abort().await,
            None => Ok(()),
        }
    }
}
