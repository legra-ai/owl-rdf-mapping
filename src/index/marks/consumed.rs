//! A bit per index entry, held beside an in-memory index or spilled beside
//! a disk-resident one.
use std::path::Path;

use super::MarksError;
use super::spilled::SpilledMarks;
use crate::index::EntryOrdinal;

/// One consumed bit per entry of an index, addressed by [`EntryOrdinal`].
///
/// Beside an in-memory index the bits are held in memory: they take one
/// bit per entry of an index that is itself in memory. Beside a
/// disk-resident index they live in an unlinked spill file read and written
/// through a bounded page cache, so no whole-graph state is held.
#[derive(Debug)]
pub enum ConsumedMarks {
    /// Bits held in memory.
    Memory {
        // bounded: one bit per entry of an index held in memory.
        words: Vec<u64>,
        count: u64,
    },
    /// Bits in a spill file.
    Spilled(Box<SpilledMarks>),
}

impl ConsumedMarks {
    /// Unmarked bits for `count` entries, spilled into `spill` when given.
    ///
    /// # Errors
    /// Returns spill-file failures, or [`MarksError::TooLarge`].
    pub async fn open(count: u64, spill: Option<&Path>) -> Result<Self, MarksError> {
        match spill {
            Some(directory) => Ok(Self::Spilled(Box::new(
                SpilledMarks::create(directory, count).await?,
            ))),
            None => {
                let words = usize::try_from(count.div_ceil(64))
                    .map_err(|_| MarksError::TooLarge { count })?;
                Ok(Self::Memory {
                    words: vec![0; words],
                    count,
                })
            }
        }
    }

    /// Mark the entry at `ordinal` consumed.
    ///
    /// # Errors
    /// Returns spill-file failures, or [`MarksError::OutOfRange`].
    pub async fn mark(&mut self, ordinal: EntryOrdinal) -> Result<(), MarksError> {
        match self {
            Self::Memory { words, count } => {
                let (word, bit) = Self::locate(ordinal, *count)?;
                words[word] |= 1 << bit;
                Ok(())
            }
            Self::Spilled(spilled) => spilled.mark(ordinal).await,
        }
    }

    /// Whether the entry at `ordinal` was marked consumed.
    ///
    /// # Errors
    /// Returns spill-file failures, or [`MarksError::OutOfRange`].
    pub async fn is_marked(&mut self, ordinal: EntryOrdinal) -> Result<bool, MarksError> {
        match self {
            Self::Memory { words, count } => {
                let (word, bit) = Self::locate(ordinal, *count)?;
                Ok(words[word] & (1 << bit) != 0)
            }
            Self::Spilled(spilled) => spilled.is_marked(ordinal).await,
        }
    }

    /// The first unmarked ordinal in `from..end`, scanning the bits in
    /// order a word or a byte at a time.
    ///
    /// # Errors
    /// Returns spill-file failures, or [`MarksError::OutOfRange`] when
    /// `end` exceeds the entry count.
    pub async fn next_unmarked(
        &mut self,
        from: u64,
        end: u64,
    ) -> Result<Option<EntryOrdinal>, MarksError> {
        match self {
            Self::Memory { words, count } => {
                if end > *count {
                    return Err(MarksError::OutOfRange {
                        ordinal: end,
                        count: *count,
                    });
                }
                Ok(Self::first_clear(words, from, end))
            }
            Self::Spilled(spilled) => spilled.next_unmarked(from, end).await,
        }
    }

    /// The first clear bit of `words` in `from..end`.
    fn first_clear(words: &[u64], from: u64, end: u64) -> Option<EntryOrdinal> {
        let mut position = from;
        while position < end {
            // In range: `end` is at most the bit count the words hold.
            let word = words[(position / 64) as usize] | ((1u64 << (position % 64)) - 1);
            if word != u64::MAX {
                let found = position - position % 64 + u64::from(word.trailing_ones());
                return (found < end).then(|| EntryOrdinal::new(found));
            }
            position = position - position % 64 + 64;
        }
        None
    }

    fn locate(ordinal: EntryOrdinal, count: u64) -> Result<(usize, u32), MarksError> {
        let position = ordinal.get();
        if position >= count {
            return Err(MarksError::OutOfRange {
                ordinal: position,
                count,
            });
        }
        // The word index fits: the words were allocated for `count` bits.
        Ok(((position / 64) as usize, (position % 64) as u32))
    }
}
