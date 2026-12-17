//! Run totals and their rendering.
use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use owl_rdf_mapping::cache::CacheOutcome;

use crate::Converter;
use crate::render::Rendered;

/// Per-document conversion counts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentCounts {
    /// Items written as Manchester syntax.
    pub written: u64,
    /// Main triples the reverse mapping refused.
    pub refused: u64,
    /// Items Manchester syntax cannot express.
    pub unrenderable: u64,
    /// Refusals and unrenderable items by reason, the reason's subject
    /// IRI cut off. Bounded by the number of distinct reason texts.
    pub reasons: BTreeMap<String, u64>,
}

impl DocumentCounts {
    /// Record one refused main triple.
    pub fn refuse(&mut self, reason: &str) {
        self.refused += 1;
        self.reason("refused", reason);
    }

    /// Record one item Manchester syntax cannot express.
    pub fn unrenderable(&mut self, reason: &str) {
        self.unrenderable += 1;
        self.reason("unrenderable", reason);
    }

    fn reason(&mut self, kind: &str, reason: &str) {
        let general = reason.split(": ").next().unwrap_or(reason);
        *self
            .reasons
            .entry(format!("{kind}: {general}"))
            .or_default() += 1;
    }

    fn absorb(&mut self, other: Self) {
        self.written += other.written;
        self.refused += other.refused;
        self.unrenderable += other.unrenderable;
        for (reason, count) in other.reasons {
            *self.reasons.entry(reason).or_default() += count;
        }
    }
}

/// Totals of one run.
#[derive(Debug)]
pub struct Report {
    converter: Converter,
    documents: usize,
    vocabulary: usize,
    pass1: Duration,
    pass2: Duration,
    total: Duration,
    peak_resident_bytes: u64,
    counts: DocumentCounts,
    index_hits: usize,
    in_memory: usize,
    indexing: Duration,
    rendering: Duration,
    vocabulary_hits: usize,
}

/// Where a converted document's index came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexSource {
    /// An in-memory index, loaded from its cached image or built on a miss.
    Memory(CacheOutcome),
    /// A governed run file from the cache, or built on a miss.
    Run(CacheOutcome),
}

impl Report {
    /// An empty report for a corpus of `documents`.
    pub fn new(converter: Converter, documents: usize) -> Self {
        Self {
            converter,
            documents,
            vocabulary: 0,
            pass1: Duration::ZERO,
            pass2: Duration::ZERO,
            total: Duration::ZERO,
            peak_resident_bytes: 0,
            counts: DocumentCounts::default(),
            index_hits: 0,
            in_memory: 0,
            indexing: Duration::ZERO,
            rendering: Duration::ZERO,
            vocabulary_hits: 0,
        }
    }

    /// Record pass 1.
    pub fn pass1(&mut self, elapsed: Duration, vocabulary: usize) {
        self.pass1 = elapsed;
        self.vocabulary = vocabulary;
    }

    /// Record one document's vocabulary cache outcome.
    pub fn vocabulary_cache(&mut self, outcome: CacheOutcome) {
        self.vocabulary_hits += usize::from(outcome == CacheOutcome::Hit);
    }

    /// Record one converted document.
    pub fn document(&mut self, rendered: Rendered, source: IndexSource, indexing: Duration) {
        let (memory, outcome) = match source {
            IndexSource::Memory(outcome) => (true, outcome),
            IndexSource::Run(outcome) => (false, outcome),
        };
        self.index_hits += usize::from(outcome == CacheOutcome::Hit);
        self.in_memory += usize::from(memory);
        self.indexing += indexing;
        self.rendering += rendered.elapsed;
        self.counts.absorb(rendered.counts);
    }

    /// Record one document converted by a competitor.
    pub fn competitor_document(&mut self, counts: DocumentCounts) {
        self.counts.absorb(counts);
    }

    /// Record pass 2.
    pub fn pass2(&mut self, elapsed: Duration) {
        self.pass2 = elapsed;
    }

    /// Record the totals.
    pub fn finish(&mut self, total: Duration, peak_resident_bytes: u64) {
        self.total = total;
        self.peak_resident_bytes = peak_resident_bytes;
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mib = self.peak_resident_bytes as f64 / f64::from(1 << 20);
        writeln!(f, "converter          {:?}", self.converter)?;
        writeln!(f, "documents          {}", self.documents)?;
        writeln!(f, "wall time          {:.3} s", self.total.as_secs_f64())?;
        writeln!(f, "peak resident      {mib:.1} MiB")?;
        if self.converter == Converter::Mapper {
            writeln!(
                f,
                "pass 1 vocabulary  {:.3} s ({} IRIs, {} cached)",
                self.pass1.as_secs_f64(),
                self.vocabulary,
                self.vocabulary_hits
            )?;
            writeln!(
                f,
                "pass 2 convert     {:.3} s ({} in memory, {} indexes cached)",
                self.pass2.as_secs_f64(),
                self.in_memory,
                self.index_hits
            )?;
            writeln!(
                f,
                "  load or index    {:.3} s summed over documents",
                self.indexing.as_secs_f64()
            )?;
            writeln!(
                f,
                "  map + write      {:.3} s summed over documents",
                self.rendering.as_secs_f64()
            )?;
            writeln!(f, "refused roots      {}", self.counts.refused)?;
            writeln!(f, "unrenderable items {}", self.counts.unrenderable)?;
            let mut reasons: Vec<_> = self.counts.reasons.iter().collect();
            reasons.sort_by(|a, b| b.1.cmp(a.1));
            for (reason, count) in reasons.into_iter().take(12) {
                writeln!(f, "  {count:>7}  {reason}")?;
            }
        }
        write!(f, "items written      {}", self.counts.written)
    }
}
