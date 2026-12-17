//! Positions of entries in an index's total order.
use std::num::NonZeroU64;

/// The position of one entry among all entries of an index, in sort order.
///
/// Stored one past the position, so `Option<EntryOrdinal>` (carried by
/// every served [`super::IndexEntry`]) costs no more than the ordinal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryOrdinal(NonZeroU64);

impl EntryOrdinal {
    /// The ordinal at `position`.
    ///
    /// # Panics
    ///
    /// When `position` is `u64::MAX`, which no index can reach.
    #[must_use]
    pub const fn new(position: u64) -> Self {
        match NonZeroU64::new(position.wrapping_add(1)) {
            Some(stored) => Self(stored),
            None => panic!("entry ordinal out of range"),
        }
    }

    /// The position.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get() - 1
    }
}
