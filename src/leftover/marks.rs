//! The consumed marks of one tracked read, kept in governed sorts.
//!
//! While the document is scanned, every scanned triple is appended to the
//! row log, and its identity goes into one sort and every consumed mark
//! into another, both keyed by [`TripleIdentity`]. When the scan has ended
//! the two sorted streams are merged once: a scanned triple without a mark
//! is left over. The left-over rows are sorted back into scan order and
//! then read from the log in passes, a bounded window at a time.
use futures_util::StreamExt;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sort_governor::{SortOutput, SortSession, SortSpec, SorterError, SorterHandle};

use super::encoded::EncodedTriple;
use super::late::LateMarks;
use super::rows::RowLog;
use super::spilled::{LeftoverRow, RowRef};
use super::window::Window;
use super::{LeftoverBudget, LeftoverSpill, LeftoverStats, TrackedReadError, TripleIdentity};
use crate::{CancellationToken, Row};

/// How far the one document scan has come.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum ScanProgress {
    #[default]
    Unopened,
    Open,
    Ended,
}

/// The sorts filled while the document is scanned.
#[derive(Default)]
struct Scanning {
    progress: ScanProgress,
    /// Every scanned triple, by identity; admitted at the first row.
    scanned: Option<SortSession<TripleIdentity, RowRef>>,
    /// Every consumed mark, each identity once; admitted at the first mark.
    consumed: Option<SortSession<TripleIdentity, TripleIdentity>>,
}

/// The passes over the left-over rows.
struct Passing {
    /// Counts the passes opened; a cursor reads only its own pass.
    generation: u64,
    /// This pass's rows in scan order; `None` once read to the end.
    source: Option<SortOutput<RowRef>>,
    /// The one row pulled past the window that did not fit it.
    ahead: Option<RowRef>,
    /// The rows this pass served, which the next pass reads.
    survivors: Option<SortSession<u64, RowRef>>,
    window: Window,
    late: LateMarks,
}

impl Scanning {
    /// Remove the files of both sorts; the first error, when both were
    /// tried.
    async fn close(&mut self) -> Result<(), SorterError> {
        let scanned = match &mut self.scanned {
            Some(scanned) => scanned.abort().await,
            None => Ok(()),
        };
        let consumed = match &mut self.consumed {
            Some(consumed) => consumed.abort().await,
            None => Ok(()),
        };
        scanned.and(consumed)
    }
}

impl Passing {
    /// Remove the files of the passes; the first error, when all were
    /// tried.
    async fn close(&mut self) -> Result<(), SorterError> {
        let source = match &mut self.source {
            Some(source) => source.close().await,
            None => Ok(()),
        };
        let survivors = match &mut self.survivors {
            Some(survivors) => survivors.abort().await,
            None => Ok(()),
        };
        let late = self.late.close().await;
        source.and(survivors).and(late)
    }
}

enum Phase {
    Scanning(Box<Scanning>),
    Passing(Box<Passing>),
}

/// The marks of one read and the sorts they live in.
pub(super) struct Marks {
    sorter: SorterHandle,
    budget: LeftoverBudget,
    /// Every scanned triple, in scan order.
    log: RowLog,
    /// The row being encoded.
    encoded: EncodedTriple,
    phase: Phase,
    stats: LeftoverStats,
}

impl Marks {
    pub(super) fn new(spill: &LeftoverSpill, budget: LeftoverBudget) -> Self {
        Self {
            sorter: spill.sorter().clone(),
            budget,
            log: RowLog::new(spill.directory().to_path_buf()),
            encoded: EncodedTriple::default(),
            phase: Phase::Scanning(Box::default()),
            stats: LeftoverStats::default(),
        }
    }

    pub(super) const fn stats(&self) -> LeftoverStats {
        self.stats
    }

    /// Admit a sort of unknown size: in memory while small, spilled past
    /// the governor's run buffer.
    async fn session<K, V>(
        sorter: &SorterHandle,
        label: &'static str,
        dedup: bool,
    ) -> Result<SortSession<K, V>, SorterError>
    where
        K: Ord + Clone + Serialize + DeserializeOwned + Send + 'static,
        V: Serialize + DeserializeOwned + Send + 'static,
    {
        let spec = SortSpec::new(0, 0).with_dedup(dedup).labelled(label);
        Ok(sorter.submit(spec).await?.into_session(dedup))
    }

    /// Note that the one document scan opens.
    pub(super) fn open_scan<E>(&mut self) -> Result<(), TrackedReadError<E>> {
        match &mut self.phase {
            Phase::Scanning(scanning) if scanning.progress == ScanProgress::Unopened => {
                scanning.progress = ScanProgress::Open;
                Ok(())
            }
            _ => Err(TrackedReadError::ScanRepeated),
        }
    }

    /// Keep the row the document scan just served; its identity.
    pub(super) async fn scanned<E>(
        &mut self,
        row: &Row<'_>,
    ) -> Result<TripleIdentity, TrackedReadError<E>> {
        let Phase::Scanning(scanning) = &mut self.phase else {
            return Err(TrackedReadError::ScanRepeated);
        };
        self.encoded.encode(row)?;
        let identity = TripleIdentity::of_encoded(&self.encoded);
        let frame = self.encoded.as_bytes();
        let len = u32::try_from(frame.len()).map_err(|_| {
            crate::index::IndexCodecError::Encode("scanned triple too large".to_owned())
        })?;
        let offset = (self.log.append(frame).await).map_err(TrackedReadError::row_log)?;
        if scanning.scanned.is_none() {
            let session = Self::session(&self.sorter, "owl-rdf-mapping-scanned", false);
            scanning.scanned = Some(session.await?);
        }
        let session = scanning.scanned.as_mut().expect("admitted above");
        session
            .push(identity, RowRef::new(identity, offset, len))
            .await?;
        self.stats.scanned += 1;
        Ok(identity)
    }

    /// Note that the document scan served its last row.
    pub(super) fn end_scan(&mut self) {
        if let Phase::Scanning(scanning) = &mut self.phase {
            scanning.progress = ScanProgress::Ended;
        }
    }

    /// Mark the triples of `identities` consumed.
    pub(super) async fn mark<E>(
        &mut self,
        identities: &[TripleIdentity],
    ) -> Result<(), TrackedReadError<E>> {
        match &mut self.phase {
            Phase::Scanning(scanning) => {
                if scanning.consumed.is_none() && !identities.is_empty() {
                    let session = Self::session(&self.sorter, "owl-rdf-mapping-consumed", true);
                    scanning.consumed = Some(session.await?);
                }
                for identity in identities {
                    let session = scanning.consumed.as_mut().expect("admitted above");
                    session.push(*identity, *identity).await?;
                    self.stats.consumed_marks += 1;
                }
            }
            Phase::Passing(passing) => {
                for identity in identities {
                    passing.late.push(&self.sorter, *identity).await?;
                    passing.window.mark(*identity);
                    self.stats.late_marks += 1;
                }
            }
        }
        Ok(())
    }

    /// Open the next pass over the left-over rows; its generation.
    pub(super) async fn open_pass<E>(
        &mut self,
        cancellation: &CancellationToken,
    ) -> Result<u64, TrackedReadError<E>> {
        match &mut self.phase {
            Phase::Scanning(scanning) => {
                if scanning.progress != ScanProgress::Ended {
                    return Err(TrackedReadError::ScanIncomplete);
                }
                let scanning = std::mem::take(&mut **scanning);
                let source = self.left_over(scanning, cancellation).await?;
                self.phase = Phase::Passing(Box::new(Passing {
                    generation: 0,
                    source: Some(source),
                    ahead: None,
                    survivors: None,
                    window: Window::default(),
                    late: LateMarks::new(),
                }));
                Ok(0)
            }
            Phase::Passing(passing) => {
                if passing.source.is_some() || passing.ahead.is_some() || !passing.window.is_empty()
                {
                    return Err(TrackedReadError::PassIncomplete);
                }
                passing.source = match passing.survivors.take() {
                    Some(mut survivors) => Some(survivors.finish().await?),
                    None => None,
                };
                passing.generation += 1;
                Ok(passing.generation)
            }
        }
    }

    /// Merge the scanned triples with the consumed marks, both in identity
    /// order, and sort the triples without a mark back into scan order.
    async fn left_over<E>(
        &mut self,
        mut scanning: Scanning,
        cancellation: &CancellationToken,
    ) -> Result<SortOutput<RowRef>, TrackedReadError<E>> {
        let mut consumed = match scanning.consumed.as_mut() {
            Some(session) => Some(session.finish().await?),
            None => None,
        };
        let mut scanned = match scanning.scanned.as_mut() {
            Some(session) => Some(session.finish().await?),
            None => None,
        };
        let mut leftovers: SortSession<u64, RowRef> =
            Self::session(&self.sorter, "owl-rdf-mapping-leftovers", false).await?;
        let mut mark = Self::next_mark(&mut consumed).await?;
        while let Some(rows) = scanned.as_mut() {
            let Some(row) = rows.next().await.transpose()? else {
                break;
            };
            if cancellation.is_cancelled() {
                return Err(TrackedReadError::Cancelled);
            }
            while mark.is_some_and(|mark| mark < row.identity()) {
                mark = Self::next_mark(&mut consumed).await?;
            }
            if mark == Some(row.identity()) {
                continue;
            }
            self.stats.leftovers += 1;
            leftovers.push(row.offset(), row).await?;
        }
        if let Some(mut consumed) = consumed {
            consumed.close().await?;
        }
        if self.stats.leftovers == 0 {
            // No row will be read back.
            self.log.close().await.map_err(TrackedReadError::row_log)?;
        }
        Ok(leftovers.finish().await?)
    }

    /// Remove every file of this read now; the read cannot go on. A file
    /// that stays does not keep the others: the first error is returned
    /// when all were tried.
    pub(super) async fn close<E>(&mut self) -> Result<(), TrackedReadError<E>> {
        let sorts = match &mut self.phase {
            Phase::Scanning(scanning) => scanning.close().await,
            Phase::Passing(passing) => passing.close().await,
        };
        let log = self.log.close().await;
        sorts?;
        log.map_err(TrackedReadError::row_log)
    }

    async fn next_mark(
        consumed: &mut Option<SortOutput<TripleIdentity>>,
    ) -> Result<Option<TripleIdentity>, SorterError> {
        match consumed {
            Some(marks) => marks.next().await.transpose(),
            None => Ok(None),
        }
    }

    /// The next row of pass `generation` not marked consumed.
    pub(super) async fn next_leftover<E>(
        &mut self,
        generation: u64,
    ) -> Result<Option<Row<'static>>, TrackedReadError<E>> {
        let Phase::Passing(passing) = &mut self.phase else {
            return Err(TrackedReadError::ScanIncomplete);
        };
        if passing.generation != generation {
            return Err(TrackedReadError::PassIncomplete);
        }
        loop {
            if let Some(row) = passing.window.next_unmarked() {
                if passing.survivors.is_none() {
                    let session = Self::session(&self.sorter, "owl-rdf-mapping-leftovers", false);
                    passing.survivors = Some(session.await?);
                }
                let survivors = passing.survivors.as_mut().expect("admitted above");
                survivors
                    .push(row.reference.offset(), row.reference)
                    .await?;
                return Ok(Some(row.row));
            }
            if passing.source.is_none() && passing.ahead.is_none() {
                return Ok(None);
            }
            Self::load(passing, &mut self.log, self.budget, &mut self.stats).await?;
        }
    }

    /// Fill the empty window with the next rows of the pass, then flag the
    /// ones marked since the scan ended.
    async fn load<E>(
        passing: &mut Passing,
        log: &mut RowLog,
        budget: LeftoverBudget,
        stats: &mut LeftoverStats,
    ) -> Result<(), TrackedReadError<E>> {
        let budget = budget.window_bytes();
        loop {
            let reference = match passing.ahead.take() {
                Some(reference) => reference,
                None => {
                    let Some(source) = passing.source.as_mut() else {
                        break;
                    };
                    match source.next().await.transpose()? {
                        Some(reference) => reference,
                        None => {
                            passing.source = None;
                            break;
                        }
                    }
                }
            };
            if !passing.window.fits(&reference, budget) {
                if passing.window.is_empty() {
                    return Err(TrackedReadError::WindowBudget {
                        needed: reference.retained_bytes(),
                        budget,
                    });
                }
                passing.ahead = Some(reference);
                break;
            }
            let frame = (log.read(reference.offset(), reference.len()).await)
                .map_err(TrackedReadError::row_log)?;
            let row = Row::shared(EncodedTriple::decode(&frame)?);
            passing.window.admit(LeftoverRow { reference, row });
        }
        if passing.window.is_empty() {
            return Ok(());
        }
        stats.windows += 1;
        stats.peak_window_bytes = stats.peak_window_bytes.max(passing.window.bytes());
        let window = &mut passing.window;
        passing
            .late
            .replay(|identity| window.mark(identity))
            .await?;
        Ok(())
    }
}
