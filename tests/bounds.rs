//! Exact resource thresholds, backend failures, cancellation and pending cleanup.
mod support;
use owl_rdf_mapping::{
    CancellationToken, LimitReached, Limits, MappingError, Pattern, RdfRead, ReadError, Row,
    TripleCursor, TripleSink, emit_axiom, read_axiom,
};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression, ObjectPropertyExpression,
};
use rdf_structural_model::{Literal, Subject, Term, Triple};
use std::num::NonZeroUsize;
use std::{
    convert::Infallible,
    future::{Future, pending},
    pin::pin,
    task::{Context, Poll, Waker},
};
use support::map_axiom;
use support::*;
/// Less than any axiom takes with a term of this many bytes.
const AXIOM: NonZeroUsize = NonZeroUsize::new(1024).unwrap();

fn axiom() -> Axiom {
    Axiom::sub_class_of(
        ClassExpression::named(iri("urn:A")),
        ClassExpression::object_some_values_from(
            ObjectPropertyExpression::named(iri("urn:p")),
            ClassExpression::named(iri("urn:B")),
        ),
    )
}
fn graph() -> (Triple, Graph<'static>) {
    let result = map_axiom(
        &axiom(),
        iri("urn:s"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    let mut rows = result.triples;
    rows.push(declaration("urn:p", "ObjectProperty"));
    (result.root, Graph::new(rows))
}
/// `n` as the depth, or as the bytes of one axiom.
fn set(limits: &mut Limits, which: usize, n: usize) {
    match which {
        0 => limits.depth = n,
        _ => limits.axiom_bytes = n.try_into().unwrap(),
    }
}
fn limit<E>(result: Result<impl Sized, ReadError<E>>) -> bool {
    matches!(result, Err(ReadError::Mapping(MappingError::Limit(_))))
}
#[test]
fn each_reverse_budget_accepts_exact_threshold_and_rejects_one_less() {
    let (root, g) = graph();
    let token = CancellationToken::default();
    for which in 0..2 {
        let succeeds = |n| {
            let mut limits = Limits::default();
            set(&mut limits, which, n);
            run(read_axiom(
                &root,
                &g,
                &owl_rdf_mapping::DocumentDeclarations,
                &limits,
                &token,
            ))
        };
        let mut upper = 1;
        while succeeds(upper).is_err() {
            upper *= 2;
            assert!(upper <= 1 << 20, "unexpected failure budget{which}");
        }
        let mut low = 0;
        while upper - low > 1 {
            let mid = low + (upper - low) / 2;
            if succeeds(mid).is_ok() {
                upper = mid
            } else {
                low = mid
            }
        }
        assert!(succeeds(upper).is_ok());
        assert!(limit(succeeds(upper - 1)), "budget{which}");
    }
}
#[test]
fn forward_budget_boundaries_are_exact_and_fail_without_partial_output() {
    let a = axiom();
    let token = CancellationToken::default();
    for which in 0..2 {
        let succeeds = |n| {
            let mut limits = Limits::default();
            set(&mut limits, which, n);
            map_axiom(&a, iri("urn:s"), &limits, &token)
        };
        let mut upper = 1;
        while succeeds(upper).is_err() {
            upper *= 2;
            assert!(upper <= 1 << 20);
        }
        let mut low = 0;
        while upper - low > 1 {
            let mid = low + (upper - low) / 2;
            if succeeds(mid).is_ok() {
                upper = mid
            } else {
                low = mid
            }
        }
        assert!(succeeds(upper).is_ok());
        assert!(matches!(succeeds(upper - 1), Err(MappingError::Limit(_))));
    }
}
#[test]
fn oversized_borrowed_annotation_and_named_terms_refuse_before_mapping() {
    let token = CancellationToken::default();
    let limits = Limits {
        axiom_bytes: AXIOM,
        ..Limits::default()
    };
    let a: Axiom = Axiom::sub_class_of(
        ClassExpression::named(iri(&format!("urn:{}", "x".repeat(AXIOM.get())))),
        ClassExpression::thing(),
    );
    assert_eq!(
        map_axiom(&a, iri("urn:s"), &limits, &token).unwrap_err(),
        MappingError::Limit(LimitReached::AxiomBytes(AXIOM))
    );
    let a = axiom().with_annotations(AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:a"),
        AnnotationValue::Literal(Literal::string("x".repeat(AXIOM.get()))),
    )]));
    assert_eq!(
        map_axiom(&a, iri("urn:s"), &limits, &token).unwrap_err(),
        MappingError::Limit(LimitReached::AxiomBytes(AXIOM))
    );
}
struct CancellingSink<'a> {
    token: &'a CancellationToken,
    count: usize,
}
impl TripleSink for CancellingSink<'_> {
    type Error = Infallible;
    async fn emit(&mut self, _triple: Triple) -> Result<(), Self::Error> {
        self.count += 1;
        self.token.cancel();
        Ok(())
    }
}
#[test]
fn cancellation_after_first_emit_returns_error_and_stops_output() {
    let token = CancellationToken::default();
    let mut sink = CancellingSink {
        token: &token,
        count: 0,
    };
    assert!(matches!(
        run(emit_axiom(
            &axiom(),
            iri("urn:s"),
            &Limits::default(),
            &token,
            &mut sink
        )),
        Err(ReadError::Mapping(MappingError::Cancelled))
    ));
    assert_eq!(sink.count, 1);
}
struct PendingGraph {
    dropped: Cell<bool>,
    polls: Cell<usize>,
}
struct PendingCursor<'a>(&'a PendingGraph);
impl Drop for PendingCursor<'_> {
    fn drop(&mut self) {
        self.0.dropped.set(true)
    }
}
impl<'a> TripleCursor<'a> for PendingCursor<'a> {
    type Error = Infallible;
    async fn next(&mut self) -> Result<Option<Row<'a>>, Self::Error> {
        self.0.polls.set(self.0.polls.get() + 1);
        pending().await
    }
}
impl RdfRead for PendingGraph {
    type Error = Infallible;
    type Cursor<'a> = PendingCursor<'a>;
    async fn query(&self, _p: Pattern<'_>, _max: usize) -> Result<Self::Cursor<'_>, Self::Error> {
        Ok(PendingCursor(self))
    }
}
#[test]
fn dropping_pending_read_releases_cursor_and_does_not_poll_again() {
    let (root, _) = graph();
    let graph = PendingGraph {
        dropped: Cell::new(false),
        polls: Cell::new(0),
    };
    let limits = Limits::default();
    let token = CancellationToken::default();
    {
        let mut future = pin!(read_axiom(
            &root,
            &graph,
            &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &token
        ));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(matches!(future.as_mut().poll(&mut cx), Poll::Pending));
        assert_eq!(graph.polls.get(), 1);
    }
    assert!(graph.dropped.get());
    assert_eq!(graph.polls.get(), 1);
}
#[derive(Debug, PartialEq)]
struct BackendFailure;
struct Failing;
impl<'a> TripleCursor<'a> for Failing {
    type Error = BackendFailure;
    async fn next(&mut self) -> Result<Option<Row<'a>>, Self::Error> {
        Err(BackendFailure)
    }
}
impl RdfRead for Failing {
    type Error = BackendFailure;
    type Cursor<'a> = Failing;
    async fn query(&self, _p: Pattern<'_>, _max: usize) -> Result<Self::Cursor<'_>, Self::Error> {
        Ok(Failing)
    }
}
#[test]
fn backend_error_retains_original_type() {
    let (root, _) = graph();
    assert!(matches!(
        run(read_axiom(
            &root,
            &Failing,
            &owl_rdf_mapping::DocumentDeclarations,
            &Limits::default(),
            &CancellationToken::default()
        )),
        Err(ReadError::Access(BackendFailure))
    ));
}
#[test]
fn identical_backend_rows_are_not_distinct_value_ambiguity() {
    let (root, mut g) = graph();
    g.rows.extend(g.rows.clone());
    assert_eq!(
        run(read_axiom(
            &root,
            &g,
            &owl_rdf_mapping::DocumentDeclarations,
            &Limits::default(),
            &CancellationToken::default()
        ))
        .unwrap(),
        axiom()
    );
}
#[test]
fn unknown_annotation_predicate_is_not_silently_discarded() {
    let a = axiom().with_annotations(AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:a"),
        AnnotationValue::Iri(iri("urn:v")),
    )]));
    let mapped = map_axiom(
        &a,
        iri("urn:s"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    let mut rows = mapped.triples;
    let node = rows
        .iter()
        .find(|t| t.predicate() == &vocab(OWL, "annotatedSource"))
        .unwrap()
        .subject()
        .clone();
    rows.push(triple(node, OWL, "onProperty", Term::Iri(iri("urn:p"))));
    rows.push(declaration("urn:p", "ObjectProperty"));
    assert!(matches!(
        run(read_axiom(
            &mapped.root,
            &Graph::new(rows),
            &owl_rdf_mapping::DocumentDeclarations,
            &Limits::default(),
            &CancellationToken::default()
        )),
        Err(ReadError::Mapping(MappingError::Unsupported(_)))
    ));
}
#[test]
fn missing_or_multiple_descriptor_metadata_is_rejected() {
    let a = axiom().with_annotations(AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:a"),
        AnnotationValue::Iri(iri("urn:v")),
    )]));
    for mode in 0..3 {
        let mapped = map_axiom(
            &a,
            iri("urn:s"),
            &Limits::default(),
            &CancellationToken::default(),
        )
        .unwrap();
        let mut rows = mapped.triples;
        let node = rows
            .iter()
            .find(|t| t.predicate() == &vocab(OWL, "annotatedSource"))
            .unwrap()
            .subject()
            .clone();
        match mode {
            0 => rows.retain(|t| t.predicate() != &vocab(OWL, "annotatedTarget")),
            1 => rows.push(triple(
                node,
                OWL,
                "annotatedTarget",
                Term::Iri(iri("urn:other")),
            )),
            _ => {
                for t in &mut rows {
                    if t.subject() == &node {
                        *t = Triple::new(
                            Subject::Iri(iri("urn:not-blank")),
                            t.predicate().clone(),
                            t.object().clone(),
                        );
                    }
                }
            }
        }
        rows.push(declaration("urn:p", "ObjectProperty"));
        assert!(
            run(read_axiom(
                &mapped.root,
                &Graph::new(rows),
                &owl_rdf_mapping::DocumentDeclarations,
                &Limits::default(),
                &CancellationToken::default()
            ))
            .is_err()
        );
    }
}

/// A `Send + Sync` stand-in for `std::cell::Cell`: the mapper's futures are `Send`.
#[derive(Debug, Default)]
struct Cell<T>(std::sync::Mutex<T>);
#[allow(dead_code)]
impl<T: Copy> Cell<T> {
    fn new(value: T) -> Self {
        Self(std::sync::Mutex::new(value))
    }
    fn get(&self) -> T {
        *self.0.lock().unwrap()
    }
    fn set(&self, value: T) {
        *self.0.lock().unwrap() = value;
    }
}
