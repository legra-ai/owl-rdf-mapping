//! Per-axiom bounds and asynchronous RDF access contracts.
use iri_rfc3987::Iri;
use rdf_structural_model::{BlankNodeId, Literal, LiteralFacets, Subject, Term, Triple};
use std::{convert::Infallible, future::Future};

use crate::Row;
use crate::document::OntologyNode;
use std::sync::atomic::{AtomicBool, Ordering};

/// Hard caps for one mapping call: mapping one axiom (or one header item)
/// to triples, or reading one back from the graph.
///
/// The counters start at zero for each call, so the caps bound what one
/// axiom may cost, however large the graph is. They do not bound the graph.
/// Exceeding a cap fails that one call with [`MappingError::Limit`], which
/// names the cap; a whole-document read reports it as the refusal of that
/// one root and goes on with the next. A cap of zero is refused as
/// `Limit("zero configuration")`.
#[derive(Debug, Clone)]
pub struct Limits {
    /// The most triples one call may read from the graph or write to the
    /// sink. Unit: triples. Default 4,096. Exceeding it fails the call
    /// with `Limit("triples")`. On the tracked `RdfRead` route it also
    /// bounds the consumed marks one item holds in memory before they are
    /// spilled (32 bytes each).
    pub max_triples: usize,
    /// The most structural nodes one call may visit: every class
    /// expression, data range, property expression, list cell and
    /// annotation counts as one. Unit: nodes. Default 1,024. Exceeding it
    /// fails the call with `Limit("nodes")`.
    pub max_nodes: usize,
    /// How deeply expressions may nest inside one axiom; this bounds the
    /// recursion, and with it the stack. Unit: nesting levels. Default 64.
    /// Exceeding it fails the call with `Limit("depth")`.
    pub max_depth: usize,
    /// The largest single term (subject, predicate or object) accepted.
    /// Unit: bytes of UTF-8 content; a literal counts its lexical form,
    /// datatype IRI and language tag, a blank node its label and scope.
    /// Default 65,536. The mapper refuses a larger term with
    /// `Limit("term bytes")`; a backend is handed this value with every
    /// query and must refuse a larger term with its own error before it
    /// allocates the row.
    pub max_term_bytes: usize,
    /// The most term content one call may read or write in total, summed
    /// over the subject, predicate and object of every triple it touches.
    /// Unit: bytes of UTF-8 content. Default 1,048,576 (1 MiB). Exceeding
    /// it fails the call with `Limit("total bytes")`.
    pub max_total_bytes: usize,
    /// The most queries one call may ask of the graph. Unit: calls to
    /// [`RdfRead::query`]. Default 4,096. Exceeding it fails the call with
    /// `Limit("queries")`.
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
///
/// This is the whole contract a store with subject, predicate and object
/// lookups implements. The mapper asks three shapes of pattern: a bound
/// subject (with or without predicate and object), `(?, owl:annotatedSource,
/// x)`, and the empty pattern, which is a scan of the whole graph. The
/// whole-document reader additionally needs to know which triples were
/// consumed; it gets that from a [`crate::ConsumptionRead`], which
/// [`crate::TrackedGraph`] adds to any `RdfRead`.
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
    /// The graph has more than one ontology header. Mapping §3.1.2: "It
    /// MUST be possible to match exactly one such pattern [of Table 4] to
    /// G in exactly one way", so the graph is not an OWL 2 ontology
    /// document. `first` and `second` are the two least header nodes in
    /// [`OntologyNode`] order, whatever order the graph served them in.
    #[error("graph has more than one ontology header (Mapping §3.1.2): {first} and {second}")]
    MultipleOntologyHeaders {
        /// The least header node; boxed to keep the error small.
        first: Box<OntologyNode>,
        /// The next header node.
        second: Box<OntologyNode>,
    },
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
    /// This triple belongs to a reification descriptor (an `owl:Axiom` or
    /// `owl:Annotation` node) whose `owl:annotatedSource`,
    /// `owl:annotatedProperty` and `owl:annotatedTarget` name a triple
    /// that is not in the graph. Every annotation pattern of Mapping
    /// §3.2.2 Table 10 and §3.2.5 Table 17 contains the annotated triple
    /// itself, so no pattern matches the descriptor; its triples stay in
    /// the graph, which "MUST be empty" at the end of §3.2.5, so the
    /// graph is not an OWL 2 DL ontology.
    #[error(
        "annotation of a triple that is not in the graph \
         (Mapping §3.2.2 Table 10, §3.2.5 Table 17)"
    )]
    AnnotatedTripleAbsent,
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
///
/// `E` is the graph reader's error. `L` is the error of the caller's
/// [`crate::DeclarationLookup`]; it defaults to [`Infallible`], the error of
/// a lookup answered from memory, so `ReadError<E>` names the error of
/// every read whose declaration lookup cannot fail, and of every operation
/// that asks no lookup at all.
#[derive(Debug, thiserror::Error)]
pub enum ReadError<E, L = Infallible> {
    #[error(transparent)]
    Mapping(#[from] MappingError),
    #[error("RDF access failed")]
    Access(E),
    /// The caller's declaration lookup failed, with its own error.
    #[error("declaration lookup failed")]
    Declarations(L),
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

pub(crate) type ReadFuture<'a, T, E, L> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, ReadError<E, L>>> + Send + 'a>>;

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
