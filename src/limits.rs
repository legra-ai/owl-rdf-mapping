//! How large one axiom may be.
use std::fmt;
use std::num::NonZeroUsize;

use owl_structural_model::MemoryBudget;

/// How deep and how large one axiom (or one header item) may be, when it is
/// written as triples or read back.
///
/// Each number has one reason: `depth` protects the stack, and `axiom_bytes`
/// the memory. Both start afresh for every axiom, so they never bound the size
/// of the graph. An axiom beyond them fails by itself, with
/// [`MappingError::Limit`](crate::MappingError::Limit): it may be valid, so it
/// is never left out as if it had no meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How deeply expressions, data ranges and annotations may nest in one
    /// axiom. By default 64 levels.
    ///
    /// Each level takes stack: at most 1 MiB for 64 levels in a build with
    /// optimisation and 2 MiB in one without. The deepest axiom of the large
    /// published ontologies has about 10. Raise it only for threads with a
    /// larger stack.
    pub depth: usize,
    /// The memory that one axiom may take, in bytes, while it is read or
    /// written: the text of its terms and a fixed size for each triple and
    /// node. By default 64 MiB, which is room for a list of tens of thousands
    /// of classes.
    ///
    /// What the store holds, such as an index in memory, is not part of it. A
    /// store is told with every query how much is left, as the largest term
    /// it may load.
    pub axiom_bytes: NonZeroUsize,
}

impl Limits {
    /// How many nodes one axiom may contain more than once, counted together.
    ///
    /// Two operands may be the same blank node, and the axiom then has the
    /// expression twice. If each of 30 levels does that, less than 200
    /// triples give a billion expressions. Memory alone does not stop that:
    /// a document could have many such axioms, each just within
    /// `axiom_bytes`. With this limit, the work for an axiom follows from the
    /// statements it is made of. Writers make a new node for every
    /// expression, so real ontologies have few or none.
    pub const REPEATED_NODES: usize = 1024;

    const DEPTH: usize = 64;
    const AXIOM_BYTES: NonZeroUsize = NonZeroUsize::new(64 << 20).unwrap();

    /// The default depth, and all of `budget` for one axiom.
    ///
    /// One document that is read or written works on one axiom at a time. A
    /// program that has several documents open gives each of them its share,
    /// not the whole budget.
    #[must_use]
    pub fn within(budget: MemoryBudget) -> Self {
        let bytes = usize::try_from(budget.limit().get()).unwrap_or(usize::MAX);
        Self {
            depth: Self::DEPTH,
            // A budget of zero still needs a number; nothing fits in one byte.
            axiom_bytes: NonZeroUsize::new(bytes).unwrap_or(NonZeroUsize::MIN),
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            depth: Self::DEPTH,
            axiom_bytes: Self::AXIOM_BYTES,
        }
    }
}

/// Which of the [`Limits`] an axiom is beyond.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LimitReached {
    /// It nests deeper than [`Limits::depth`].
    Depth(usize),
    /// It takes more memory than [`Limits::axiom_bytes`].
    AxiomBytes(NonZeroUsize),
    /// It contains blank nodes more than once, over
    /// [`Limits::REPEATED_NODES`] times in all.
    RepeatedNodes,
}

impl fmt::Display for LimitReached {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Depth(levels) => write!(
                formatter,
                "the axiom nests deeper than {levels} levels (`Limits::depth`)"
            ),
            Self::AxiomBytes(bytes) => write!(
                formatter,
                "the axiom takes more than {bytes} bytes of memory (`Limits::axiom_bytes`)"
            ),
            Self::RepeatedNodes => write!(
                formatter,
                "the axiom contains the same blank nodes more than {} times over",
                Limits::REPEATED_NODES
            ),
        }
    }
}
