//! What one mapping call may use of its limits, and what it has used.
use rdf_structural_model::{Subject, Term};

use crate::bounded::{blank_bytes, literal_bytes};
use crate::{CancellationToken, Limits, MappingError, Row};

/// The limits and the cancellation of one mapping call.
pub(crate) struct Budget<'a> {
    pub limits: &'a Limits,
    pub cancel: &'a CancellationToken,
    spent: Spent,
}
impl<'a> Budget<'a> {
    pub fn new(limits: &'a Limits, cancel: &'a CancellationToken) -> Result<Self, MappingError> {
        if [
            limits.max_triples,
            limits.max_nodes,
            limits.max_depth,
            limits.max_term_bytes,
            limits.max_total_bytes,
            limits.max_queries,
        ]
        .contains(&0)
        {
            return Err(MappingError::Limit("zero configuration"));
        }
        let result = Self {
            limits,
            cancel,
            spent: Spent::default(),
        };
        result.check(0)?;
        Ok(result)
    }
    pub fn check(&self, depth: usize) -> Result<(), MappingError> {
        if self.cancel.is_cancelled() {
            return Err(MappingError::Cancelled);
        }
        if depth > self.limits.max_depth {
            return Err(MappingError::Limit("depth"));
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
    pub fn node(&mut self, depth: usize) -> Result<(), MappingError> {
        self.check(depth)?;
        self.spent.node(self.limits)
    }
    pub fn query(&mut self) -> Result<(), MappingError> {
        self.check(0)?;
        self.spent.query(self.limits)
    }
    pub fn triple(&mut self, triple: &Row<'_>) -> Result<(), MappingError> {
        self.check(0)?;
        let subject = match triple.subject() {
            Subject::Iri(v) => v.as_str().len(),
            Subject::BlankNode(v) => blank_bytes(v)?,
            Subject::Extension(v) => match *v {},
        };
        let object = match triple.object() {
            Term::Iri(v) => v.as_str().len(),
            Term::BlankNode(v) => blank_bytes(v)?,
            Term::Literal(v) => literal_bytes(v)?,
            Term::Triple(_) => return Err(MappingError::Unsupported("RDF triple term")),
            Term::Extension(v) => match *v {},
        };
        let predicate = triple.predicate().as_str().len();
        if [subject, predicate, object]
            .iter()
            .any(|n| *n > self.limits.max_term_bytes)
        {
            return Err(MappingError::Limit("term bytes"));
        }
        let bytes = subject
            .checked_add(predicate)
            .and_then(|n| n.checked_add(object))
            .ok_or(MappingError::Limit("bytes"))?;
        self.spent.triple(bytes, self.limits)
    }
}

/// The counters of one call.
///
/// They are copied before rows are read that may turn out to belong to
/// another axiom, and put back when they do: such rows are dropped, so they
/// are no part of what this axiom costs in memory.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Spent {
    triples: usize,
    bytes: usize,
    nodes: usize,
    queries: usize,
}

impl Spent {
    pub(crate) fn node(&mut self, limits: &Limits) -> Result<(), MappingError> {
        Self::charge(&mut self.nodes, 1, limits.max_nodes, "nodes")
    }

    pub(crate) fn query(&mut self, limits: &Limits) -> Result<(), MappingError> {
        Self::charge(&mut self.queries, 1, limits.max_queries, "queries")
    }

    /// Charge one triple with `bytes` of text.
    pub(crate) fn triple(&mut self, bytes: usize, limits: &Limits) -> Result<(), MappingError> {
        Self::charge(&mut self.triples, 1, limits.max_triples, "triples")?;
        Self::charge(
            &mut self.bytes,
            bytes,
            limits.max_total_bytes,
            "total bytes",
        )
    }

    fn charge(
        value: &mut usize,
        amount: usize,
        max: usize,
        name: &'static str,
    ) -> Result<(), MappingError> {
        let next = value.checked_add(amount).ok_or(MappingError::Limit(name))?;
        if next > max {
            return Err(MappingError::Limit(name));
        }
        *value = next;
        Ok(())
    }
}
