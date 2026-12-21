//! Counters of one tracked read.

/// What left-over detection did for one document read; for measurement
/// and for checking its bounds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LeftoverStats {
    /// Triples the document scan served.
    pub scanned: u64,
    /// Consumed marks made before the scan ended, repeats included.
    pub consumed_marks: u64,
    /// Triples unmarked when the scan ended.
    pub leftovers: u64,
    /// Consumed marks made after the scan ended, by the translation of
    /// class expressions and data ranges no axiom uses.
    pub late_marks: u64,
    /// Windows of left-over rows loaded.
    pub windows: u64,
    /// The most bytes one window held.
    pub peak_window_bytes: usize,
}
