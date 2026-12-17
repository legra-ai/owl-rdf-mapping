#![allow(dead_code)]
use iri_rfc3987::Iri;
use owl_rdf_mapping::{CancellationToken, OwnedPattern, Pattern, RdfRead, Row, TripleCursor};
use rdf_structural_model::{Subject, Term, Triple};
use std::{
    convert::Infallible,
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};
pub const OWL: &str = "http://www.w3.org/2002/07/owl#";
pub const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
pub fn iri(s: &str) -> Iri<String> {
    Iri::parse_owned(s.to_owned()).unwrap()
}
pub fn vocab(ns: &str, p: &str) -> Iri<String> {
    iri(&format!("{ns}{p}"))
}
pub fn triple(s: Subject, ns: &str, p: &str, o: Term) -> Triple {
    Triple::new(s, vocab(ns, p), o)
}
pub fn declaration(p: &str, kind: &str) -> Triple {
    triple(
        Subject::Iri(iri(p)),
        RDF,
        "type",
        Term::Iri(vocab(OWL, kind)),
    )
}
pub fn term(s: &Subject) -> Term {
    match s {
        Subject::Iri(v) => Term::Iri(v.clone()),
        Subject::BlankNode(v) => Term::BlankNode(v.clone()),
        Subject::Extension(v) => match *v {},
    }
}
pub fn run<F: Future>(future: F) -> F::Output {
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    let mut future = pin!(future);
    match future.as_mut().poll(&mut cx) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("memory fixture unexpectedly pending"),
    }
}
pub struct Graph<'a> {
    // bounded: each test fixture contains fewer than 100 triples.
    pub rows: Vec<Triple>,
    pub polls: Cell<usize>,
    pub cancellation: Option<(&'a CancellationToken, usize)>,
}
impl Graph<'_> {
    pub fn new(rows: Vec<Triple>) -> Self {
        Self {
            rows,
            polls: Cell::new(0),
            cancellation: None,
        }
    }
}
pub struct Cursor<'a> {
    graph: &'a Graph<'a>,
    pattern: OwnedPattern,
    index: usize,
}
impl<'a> TripleCursor<'a> for Cursor<'a> {
    type Error = Infallible;
    async fn next(&mut self) -> Result<Option<Row<'a>>, Self::Error> {
        let polls = self.graph.polls.get() + 1;
        self.graph.polls.set(polls);
        if let Some((token, at)) = self.graph.cancellation
            && polls == at
        {
            token.cancel();
        }
        while let Some(row) = self.graph.rows.get(self.index) {
            self.index += 1;
            if self.pattern.matches(row) {
                return Ok(Some(Row::of(row)));
            }
        }
        Ok(None)
    }
}
impl RdfRead for Graph<'_> {
    type Error = Infallible;
    type Cursor<'a>
        = Cursor<'a>
    where
        Self: 'a;
    async fn query(
        &self,
        pattern: Pattern<'_>,
        _max_term_bytes: usize,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        Ok(Cursor {
            graph: self,
            pattern: pattern.owned(),
            index: 0,
        })
    }
}
/// Test fixture: a mapped axiom collected from the streaming sink for assertions.
#[derive(Debug)]
pub struct MappedAxiom {
    pub root: Triple,
    // bounded: one test axiom maps to fewer than 100 triples.
    pub triples: Vec<Triple>,
}
/// Test-only sink that keeps every emitted triple in memory.
#[derive(Default)]
pub struct CollectingSink(pub Vec<Triple>);
impl owl_rdf_mapping::TripleSink for CollectingSink {
    type Error = Infallible;
    async fn emit(&mut self, triple: Triple) -> Result<(), Self::Error> {
        self.0.push(triple);
        Ok(())
    }
}
/// Stream one axiom through `emit_axiom` into a [`CollectingSink`].
pub fn map_axiom(
    axiom: &owl_structural_model::Axiom,
    scope: Iri<String>,
    limits: &owl_rdf_mapping::Limits,
    cancellation: &CancellationToken,
) -> Result<MappedAxiom, owl_rdf_mapping::MappingError> {
    let mut sink = CollectingSink::default();
    match run(owl_rdf_mapping::emit_axiom(
        axiom,
        scope,
        limits,
        cancellation,
        &mut sink,
    )) {
        Ok(root) => Ok(MappedAxiom {
            root,
            triples: sink.0,
        }),
        Err(owl_rdf_mapping::ReadError::Mapping(error)) => Err(error),
        Err(owl_rdf_mapping::ReadError::Access(never)) => match never {},
    }
}

/// A `Send + Sync` stand-in for `std::cell::Cell`: the mapper's futures are `Send`.
#[derive(Debug, Default)]
pub struct Cell<T>(std::sync::Mutex<T>);
#[allow(dead_code)]
impl<T: Copy> Cell<T> {
    pub fn new(value: T) -> Self {
        Self(std::sync::Mutex::new(value))
    }
    pub fn get(&self) -> T {
        *self.0.lock().unwrap()
    }
    pub fn set(&self, value: T) {
        *self.0.lock().unwrap() = value;
    }
}
