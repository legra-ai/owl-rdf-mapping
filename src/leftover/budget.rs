//! The memory a tracked graph may hold for its final passes.
use std::num::NonZeroUsize;

/// The memory budget of left-over detection that is not a sort.
///
/// The sorts are governed by the process-wide `sort_governor::SorterHandle`
/// the tracked graph is given: its byte ceiling bounds them and they spill
/// past it. This budget bounds the one other structure that grows with the
/// number of left-over triples: the window of left-over rows the final
/// passes keep in memory at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeftoverBudget {
    window_bytes: NonZeroUsize,
}

impl LeftoverBudget {
    /// A 4 MiB window.
    pub const DEFAULT: Self = Self {
        window_bytes: NonZeroUsize::new(4 << 20).expect("nonzero"),
    };

    /// At most `window_bytes` of left-over rows in memory at a time.
    ///
    /// The unit is bytes of retained rows: the encoded size of a row's
    /// terms plus a fixed allowance of 256 bytes for its bookkeeping. A
    /// single row
    /// larger than the whole window is refused with
    /// [`super::TrackedReadError::WindowBudget`], never held regardless.
    #[must_use]
    pub const fn new(window_bytes: NonZeroUsize) -> Self {
        Self { window_bytes }
    }

    /// The window bound in bytes.
    #[must_use]
    pub const fn window_bytes(&self) -> usize {
        self.window_bytes.get()
    }
}

impl Default for LeftoverBudget {
    fn default() -> Self {
        Self::DEFAULT
    }
}
