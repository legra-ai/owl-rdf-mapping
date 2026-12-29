//! What one mapping call may use of its limits, and what it has used.
use std::hash::BuildHasher;

use hashbrown::{DefaultHashBuilder, HashSet};
use owl_structural_model::ClassExpression;
use rdf_structural_model::{Subject, Term, Triple};

use crate::bounded::{blank_bytes, literal_bytes};
use crate::{CancellationToken, LimitReached, Limits, MappingError, Row};

/// The limits and the cancellation of one mapping call.
pub(crate) struct Budget<'a> {
    limits: &'a Limits,
    cancel: &'a CancellationToken,
    spent: Spent,
    /// The deepest level entered so far; each is charged once.
    deepest: usize,
    expanded: Expanded,
}

impl<'a> Budget<'a> {
    /// The identity of a row while the item is recorded, in a vector that has
    /// just grown.
    const TRIPLE: usize = 3 * 32;
    /// A row that owns its terms, in a vector that has just grown.
    const ROW: usize = size_of::<Triple>() + 3 * size_of::<Row<'_>>() + 16;
    /// An operand in a vector that has just grown.
    const NODE: usize = 3 * size_of::<ClassExpression>() + 64;
    /// A blank node in a set that has just grown.
    const BLANK: usize = 4 * size_of::<Subject>();
    /// The text of a term that is nothing special.
    const ORDINARY_TERM: usize = 64 << 10;
    /// The futures that wait at one level for the next.
    const LEVEL: usize = 8 << 10;

    pub fn new(limits: &'a Limits, cancel: &'a CancellationToken) -> Result<Self, MappingError> {
        let result = Self {
            limits,
            cancel,
            spent: Spent::default(),
            deepest: 0,
            expanded: Expanded::default(),
        };
        result.check(0)?;
        Ok(result)
    }

    pub fn check(&self, depth: usize) -> Result<(), MappingError> {
        if self.cancel.is_cancelled() {
            return Err(MappingError::Cancelled);
        }
        if depth > self.limits.depth {
            return Err(MappingError::Limit(LimitReached::Depth(self.limits.depth)));
        }
        Ok(())
    }

    /// What was used so far, to give back what is used from here on.
    pub fn spent(&self) -> Spent {
        self.spent
    }

    /// Give back everything used since `before` was taken.
    pub fn give_back_to(&mut self, before: Spent) {
        self.spent = before;
    }

    /// Give back the rows read since `before` was taken: they are dropped.
    /// What was made of them stays charged.
    pub fn give_back_rows_to(&mut self, before: Spent) {
        self.spent.rows = before.rows;
    }

    /// The largest term that a store may load: what is left, but not less
    /// than a term of ordinary size. That one is loaded and then refused here,
    /// with an error that names the limit; a store can only say that a term
    /// is too large.
    pub fn largest_term(&self) -> usize {
        let left = self.limits.axiom_bytes.get();
        left.saturating_sub(self.spent.total())
            .max(Self::ORDINARY_TERM)
    }

    /// Charge one structural node at `depth`.
    pub fn node(&mut self, depth: usize) -> Result<(), MappingError> {
        self.check(depth)?;
        let levels = depth.saturating_sub(self.deepest);
        self.deepest = self.deepest.max(depth);
        let levels = levels.saturating_mul(Self::LEVEL);
        self.charge(levels.saturating_add(Self::NODE), 0)
    }

    /// Charge a blank node that is generated, or remembered as a list cell.
    pub fn blank(&mut self, depth: usize) -> Result<(), MappingError> {
        self.check(depth)?;
        self.charge(Self::BLANK, 0)
    }

    /// Note that the expression of `node` is read, for the first time or
    /// again.
    pub fn expand(&mut self, node: &Subject) -> Result<(), MappingError> {
        self.expanded.enter(node)
    }

    /// Charge `bytes` of text that the axiom contains.
    pub fn text(&mut self, bytes: usize) -> Result<(), MappingError> {
        self.check(0)?;
        self.charge(bytes, 0)
    }

    /// Charge one triple: its row for as long as that is held, and its text
    /// once more for what is made of it.
    pub fn triple(&mut self, triple: &Row<'_>) -> Result<(), MappingError> {
        self.check(0)?;
        let subject = match triple.subject() {
            Subject::Iri(v) => v.as_str().len(),
            Subject::BlankNode(v) => blank_bytes(v),
            Subject::Extension(v) => match *v {},
        };
        let object = match triple.object() {
            Term::Iri(v) => v.as_str().len(),
            Term::BlankNode(v) => blank_bytes(v),
            Term::Literal(v) => literal_bytes(v),
            Term::Triple(_) => return Err(MappingError::Unsupported("RDF triple term")),
            Term::Extension(v) => match *v {},
        };
        let text = subject
            .saturating_add(triple.predicate().as_str().len())
            .saturating_add(object);
        self.charge(
            text.saturating_add(Self::TRIPLE),
            text.saturating_add(Self::ROW),
        )
    }

    fn charge(&mut self, kept: usize, rows: usize) -> Result<(), MappingError> {
        let most = self.limits.axiom_bytes;
        let spent = Spent {
            kept: self.spent.kept.saturating_add(kept),
            rows: self.spent.rows.saturating_add(rows),
        };
        if spent.total() > most.get() {
            return Err(MappingError::Limit(LimitReached::AxiomBytes(most)));
        }
        self.spent = spent;
        Ok(())
    }
}

/// The bytes one call used.
///
/// They are copied before rows are read that may turn out to belong to
/// another axiom, and put back when they do: such rows are dropped, so they
/// are no part of what this axiom costs in memory.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Spent {
    /// What stays until the axiom is made.
    kept: usize,
    /// The rows held at the moment.
    rows: usize,
}

impl Spent {
    const fn total(self) -> usize {
        self.kept.saturating_add(self.rows)
    }
}

/// The blank nodes whose expressions one axiom contains.
#[derive(Default)]
struct Expanded {
    /// Hashes, not nodes: two nodes with one hash count as a repetition, and
    /// that is harmless, because many are allowed.
    // bounded: one entry for each node, charged with it.
    nodes: HashSet<u64>,
    hasher: DefaultHashBuilder,
    repeated: usize,
}

impl Expanded {
    fn enter(&mut self, node: &Subject) -> Result<(), MappingError> {
        if self.nodes.insert(self.hasher.hash_one(node)) {
            return Ok(());
        }
        self.repeated += 1;
        if self.repeated > Limits::REPEATED_NODES {
            return Err(MappingError::Limit(LimitReached::RepeatedNodes));
        }
        Ok(())
    }
}
