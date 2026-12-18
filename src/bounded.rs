//! Per-axiom bounds and asynchronous RDF access contracts.
use iri_rfc3987::Iri;
use rdf_structural_model::{BlankNodeId, Literal, LiteralFacets, Subject, Term, Triple};
use std::future::Future;

use crate::Row;
use std::sync::atomic::{AtomicBool, Ordering};

/// Hard caps for one mapping call; no graph-wide state is retained.
#[derive(Debug, Clone)]
pub struct Limits {
    pub max_triples: usize,
    pub max_nodes: usize,
    pub max_depth: usize,
    pub max_term_bytes: usize,
    pub max_total_bytes: usize,
    pub max_queries: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_triples: 4096,
            max_nodes: 1024,
            max_depth: 64,
            max_term_bytes: 65536,
            max_total_bytes: 1048576,
            max_queries: 4096,
        }
    }
}
/// Caller-owned cooperative cancellation; checked around each await and mapping step.
#[derive(Debug, Default)]
pub struct CancellationToken(AtomicBool);
impl CancellationToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
/// An exact RDF pattern, borrowing its bound terms. A reader must scope it
/// to one selected graph.
///
/// A probe borrows the terms it already holds instead of cloning them; a
/// backend that keeps the pattern past [`RdfRead::query`] takes an
/// [`OwnedPattern`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Pattern<'p> {
    pub subject: Option<&'p Subject>,
    pub predicate: Option<&'p Iri<String>>,
    pub object: Option<&'p Term>,
}
impl Pattern<'_> {
    pub fn matches(&self, triple: &Triple) -> bool {
        self.admits(&Row::of(triple))
    }

    /// Whether `row` matches the pattern.
    pub fn admits(&self, row: &Row<'_>) -> bool {
        self.subject.is_none_or(|v| v == row.subject())
            && self.predicate.is_none_or(|v| v == row.predicate())
            && self.object.is_none_or(|v| v == row.object())
    }

    /// An owned copy, for a cursor that outlives the borrowed terms.
    #[must_use]
    pub fn owned(&self) -> OwnedPattern {
        OwnedPattern {
            subject: self.subject.cloned(),
            predicate: self.predicate.cloned(),
            object: self.object.cloned(),
        }
    }
}
/// A [`Pattern`] owning its bound terms.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnedPattern {
    pub subject: Option<Subject>,
    pub predicate: Option<Iri<String>>,
    pub object: Option<Term>,
}
impl OwnedPattern {
    /// The pattern borrowing these terms.
    #[must_use]
    pub fn as_pattern(&self) -> Pattern<'_> {
        Pattern {
            subject: self.subject.as_ref(),
            predicate: self.predicate.as_ref(),
            object: self.object.as_ref(),
        }
    }

    pub fn matches(&self, triple: &Triple) -> bool {
        self.as_pattern().matches(triple)
    }

    /// Whether `row` matches the pattern.
    pub fn admits(&self, row: &Row<'_>) -> bool {
        self.as_pattern().admits(row)
    }
}
/// Lazy cursor over distinct matching triples. Do not materialize a graph in `next`.
/// Dropping the read future/cursor must release any outstanding access resources.
///
/// Each [`Row`] may lend terms the backend keeps for the read `'a`, so
/// serving a row need not copy a string.
pub trait TripleCursor<'a>: Send {
    type Error: Send;
    fn next(&mut self) -> impl Future<Output = Result<Option<Row<'a>>, Self::Error>> + Send;
}
/// Async access to a caller-selected graph. Queries must be lazy and obey the pattern.
/// The mapper bounds polls and retained rows. The backend MUST enforce
/// `max_term_bytes` (UTF-8 content including literal metadata/blank scope)
/// before allocating an owned returned row, and bound its own I/O buffers.
/// Cancellation is cooperative around awaits; drop a pending read future to
/// interrupt pending I/O promptly. Counts and bytes measure content, not String capacity.
pub trait RdfRead: Sync {
    type Error: Send;
    type Cursor<'a>: TripleCursor<'a, Error = Self::Error> + Send
    where
        Self: 'a;
    fn query(
        &self,
        pattern: Pattern<'_>,
        max_term_bytes: usize,
    ) -> impl Future<Output = Result<Self::Cursor<'_>, Self::Error>> + Send;

    /// Whether the empty pattern streams the complete group of every
    /// `rdf:type owl:Ontology` subject before any other triple. The reverse
    /// mapping then judges the ontology header (Mapping §3.1.2, Table 4)
    /// from that prefix instead of a second scan of the whole graph.
    fn scans_ontologies_first(&self) -> bool {
        false
    }

    /// Start recording the rows served from now on as consumed by one
    /// item. Mapping §3 makes a graph OWL 2 DL only when every triple is
    /// consumed; a backend that keeps no marks ignores this, while
    /// [`crate::index::IndexedGraph`] keeps one bit per index entry.
    fn begin_consumption(&self) {}

    /// Stop recording; mark the recorded rows consumed when `consumed`.
    fn end_consumption(
        &self,
        consumed: bool,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send {
        let _ = consumed;
        std::future::ready(Ok(()))
    }

    /// Hold the latest row of the full scan (the empty pattern) as the
    /// current item's main row, so later scans do not displace it.
    fn hold_scanned(&self) {}

    /// Mark the held row of the full scan consumed.
    fn consume_scanned(&self) -> impl Future<Output = Result<(), Self::Error>> + Send {
        std::future::ready(Ok(()))
    }

    /// After the mapping, every triple never marked consumed, in scan
    /// order; `None` from a backend that keeps no marks.
    fn unconsumed(
        &self,
        max_term_bytes: usize,
    ) -> impl Future<Output = Result<Option<Self::Cursor<'_>>, Self::Error>> + Send {
        let _ = max_term_bytes;
        std::future::ready(Ok(None))
    }
}
/// Awaited output provides backpressure, without buffering an ontology.
pub trait TripleSink: Send {
    type Error: Send;
    fn emit(&mut self, triple: Triple) -> impl Future<Output = Result<(), Self::Error>> + Send;
}
/// Structural mapping failure, distinct from backend failures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MappingError {
    #[error("mapping limit exceeded: {0}")]
    Limit(&'static str),
    #[error("mapping cancelled")]
    Cancelled,
    #[error("unsupported OWL/RDF structure: {0}")]
    Unsupported(&'static str),
    #[error("malformed or ambiguous RDF mapping: {0}")]
    Malformed(&'static str),
    #[error("cyclic RDF structure")]
    Cycle,
    /// The graph has no ontology header (Mapping §3.1.2, Table 4): it is
    /// not an OWL 2 ontology document.
    #[error("graph has no ontology header (no x rdf:type owl:Ontology)")]
    MissingOntologyHeader,
    /// A property is not declared as the kind its mapping pattern accepts,
    /// or is declared as more than one kind (Mapping §3.2.4, `OPE(x)`,
    /// `DPE(x)`, `AP(x)` for an IRI `x`).
    #[error("{expected} declaration required or conflicting: {property}")]
    PropertyTyping {
        /// The property kinds the pattern accepts at this position.
        expected: ExpectedProperty,
        /// The property IRI.
        property: String,
    },
    /// No mapped structure consumed this triple, so the graph is not an
    /// OWL 2 DL ontology (Mapping §3: no triples may be left over).
    #[error("triple left over: no OWL 2 DL structure consumes it")]
    Unconsumed,
    /// A class assertion names a class that is not declared as a class, or is
    /// also declared as a datatype (Mapping §3.2.4, `CE(x)` for an IRI `x`).
    #[error("class declaration required or conflicting: {0}")]
    ClassTyping(String),
    /// A data range names a datatype that is not declared as a datatype, or
    /// is also declared as a class (Mapping §3.2.3, `DR(x)` for an IRI `x`).
    #[error("datatype declaration required or conflicting: {0}")]
    DatatypeTyping(String),
    /// A structural node carries two distinct values for a predicate that
    /// its mapping pattern allows once; no unique structure matches.
    #[error("ambiguous RDF mapping: multiple distinct values for {0}")]
    Ambiguous(String),
    /// A list's last `rdf:rest` is an IRI other than `rdf:nil`, so it is not
    /// a sequence (Mapping §3, Table 3: `T(SEQ ...)` ends in `rdf:nil`).
    #[error("RDF list ends in {0}, not rdf:nil (Mapping §3, Table 3)")]
    ListTerminator(String),
}
impl MappingError {
    /// `property` is not declared as exactly one of the `expected` kinds.
    pub fn property_typing(expected: ExpectedProperty, property: &Iri<String>) -> Self {
        Self::PropertyTyping {
            expected,
            property: property.to_string(),
        }
    }
}
/// The property kinds a mapping pattern accepts at one position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExpectedProperty {
    /// An object property (`OPE(x)`).
    Object,
    /// A data property (`DPE(x)`).
    Data,
    /// An annotation property (`AP(x)`).
    Annotation,
    /// An object or a data property, told apart by its declaration.
    ObjectOrData,
    /// A property of any kind, told apart by its declaration.
    Any,
}
impl std::fmt::Display for ExpectedProperty {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Object => "object property",
            Self::Data => "data property",
            Self::Annotation => "annotation property",
            Self::ObjectOrData => "object or data property",
            Self::Any => "object, data or annotation property",
        })
    }
}
/// Backend errors retain their original type.
#[derive(Debug, thiserror::Error)]
pub enum ReadError<E> {
    #[error(transparent)]
    Mapping(#[from] MappingError),
    #[error("RDF access failed")]
    Access(E),
}
pub(crate) struct Budget<'a> {
    pub limits: &'a Limits,
    pub cancel: &'a CancellationToken,
    triples: usize,
    bytes: usize,
    nodes: usize,
    queries: usize,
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
            triples: 0,
            bytes: 0,
            nodes: 0,
            queries: 0,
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
    pub fn node(&mut self, depth: usize) -> Result<(), MappingError> {
        self.check(depth)?;
        charge(&mut self.nodes, 1, self.limits.max_nodes, "nodes")
    }
    pub fn query(&mut self) -> Result<(), MappingError> {
        self.check(0)?;
        charge(&mut self.queries, 1, self.limits.max_queries, "queries")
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
        charge(&mut self.triples, 1, self.limits.max_triples, "triples")?;
        charge(
            &mut self.bytes,
            bytes,
            self.limits.max_total_bytes,
            "total bytes",
        )
    }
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

pub(crate) type ReadFuture<'a, T, E> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, ReadError<E>>> + Send + 'a>>;

pub(crate) fn blank_bytes(value: &BlankNodeId) -> Result<usize, MappingError> {
    value
        .scope()
        .as_str()
        .len()
        .checked_add(value.label().len())
        .ok_or(MappingError::Limit("term bytes"))
}
pub(crate) fn literal_bytes(value: &Literal) -> Result<usize, MappingError> {
    let facets = match value.metadata().facets() {
        LiteralFacets::None => 0,
        LiteralFacets::Language(tag) => tag.as_str().len(),
        LiteralFacets::Directional { language, .. } => language
            .as_str()
            .len()
            .checked_add(3)
            .ok_or(MappingError::Limit("term bytes"))?,
    };
    value
        .lexical()
        .len()
        .checked_add(value.metadata().datatype().as_str().len())
        .and_then(|n| n.checked_add(facets))
        .ok_or(MappingError::Limit("term bytes"))
}
