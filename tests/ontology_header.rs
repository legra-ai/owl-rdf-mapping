//! Ontology header mapping streams identity triples, then one item at a time.
mod support;
use std::{
    convert::Infallible,
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

use owl_rdf_mapping::{
    CancellationToken, HeaderError, HeaderItem, HeaderItems, HeaderMapError, Limits, MappingError,
    OntologyHeader, TripleSink,
};
use owl_structural_model::{Annotation, AnnotationValue, AxiomAnnotations, OntologyId};
use rdf_structural_model::{BlankNodeId, Literal, Subject, Term, Triple};
use support::{OWL, RDF, iri, run, triple};

/// Items served from a fixed list; records how many pulls were made.
struct Items<'a> {
    // bounded: each test supplies fewer than ten items.
    items: Vec<HeaderItem>,
    pulls: &'a Cell<usize>,
    exhausted: bool,
}
impl<'a> Items<'a> {
    fn new(mut items: Vec<HeaderItem>, pulls: &'a Cell<usize>) -> Self {
        items.reverse();
        Self {
            items,
            pulls,
            exhausted: false,
        }
    }
}
impl HeaderItems for Items<'_> {
    type Error = &'static str;
    async fn next(&mut self) -> Result<Option<HeaderItem>, Self::Error> {
        let pulls = self.pulls.get();
        self.pulls.set(pulls + 1);
        let Some(item) = self.items.pop() else {
            assert!(
                !self.exhausted,
                "an exhausted source must not be pulled again"
            );
            self.exhausted = true;
            return Ok(None);
        };
        Ok(Some(item))
    }
}

/// Endless import source: the header is unbounded, each item is bounded.
struct Endless(usize);
impl HeaderItems for Endless {
    type Error = &'static str;
    async fn next(&mut self) -> Result<Option<HeaderItem>, Self::Error> {
        self.0 += 1;
        Ok(Some(HeaderItem::Import(iri(&format!(
            "urn:import:{}",
            self.0
        )))))
    }
}

/// Sink that records triples, refusing each once to exercise back-pressure.
#[derive(Default)]
struct Recorder<'a> {
    // bounded: each test emits fewer than twenty triples.
    seen: Vec<Triple>,
    blocked: bool,
    pulls_at_emit: Vec<usize>,
    pulls: Option<&'a Cell<usize>>,
}
impl TripleSink for Recorder<'_> {
    type Error = Infallible;
    async fn emit(&mut self, triple: Triple) -> Result<(), Self::Error> {
        std::future::poll_fn(|_| {
            if self.blocked {
                self.blocked = false;
                Poll::Ready(())
            } else {
                self.blocked = true;
                Poll::Pending
            }
        })
        .await;
        if let Some(pulls) = self.pulls {
            self.pulls_at_emit.push(pulls.get());
        }
        self.seen.push(triple);
        Ok(())
    }
}

/// Sink that cancels after a fixed number of triples.
struct Cancelling<'a> {
    token: &'a CancellationToken,
    left: usize,
}
impl TripleSink for Cancelling<'_> {
    type Error = Infallible;
    async fn emit(&mut self, _triple: Triple) -> Result<(), Self::Error> {
        self.left -= 1;
        if self.left == 0 {
            self.token.cancel();
        }
        Ok(())
    }
}

fn drive<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
    }
}

fn ontology(subject: &Subject, predicate: &str, object: &str) -> Triple {
    triple(subject.clone(), OWL, predicate, Term::Iri(iri(object)))
}

fn import(value: &str) -> HeaderItem {
    HeaderItem::Import(iri(value))
}

#[test]
fn versioned_header_emits_identity_then_pulls_each_import_after_delivery() {
    // OWL 2 Mapping to RDF Graphs, Second Edition, Table 1, named Ontology row.
    let id = OntologyId::versioned(iri("urn:ontology"), iri("urn:version"));
    let header = OntologyHeader::try_new(&id, None).unwrap();
    let subject = Subject::Iri(iri("urn:ontology"));
    let pulls = Cell::new(0);
    let mut items = Items::new(
        vec![import("urn:import:one"), import("urn:import:two")],
        &pulls,
    );
    let (limits, cancel) = (Limits::default(), CancellationToken::default());
    let mut sink = Recorder {
        pulls: Some(&pulls),
        ..Recorder::default()
    };
    drive(header.emit(&mut items, iri("urn:scope"), &limits, &cancel, &mut sink)).unwrap();
    assert_eq!(
        sink.seen,
        [
            triple(
                subject.clone(),
                RDF,
                "type",
                Term::Iri(iri(&format!("{OWL}Ontology")))
            ),
            ontology(&subject, "versionIRI", "urn:version"),
            ontology(&subject, "imports", "urn:import:one"),
            ontology(&subject, "imports", "urn:import:two"),
        ]
    );
    assert_eq!(sink.pulls_at_emit, [0, 0, 1, 2]);
    assert_eq!(pulls.get(), 3);
}

#[test]
fn anonymous_header_uses_the_supplied_blank_subject() {
    let anonymous = OntologyId::anonymous();
    let blank = BlankNodeId::try_new(iri("urn:document-scope"), "ontology".to_owned()).unwrap();
    let header = OntologyHeader::try_new(&anonymous, Some(blank.clone())).unwrap();
    let subject = Subject::BlankNode(blank);
    assert_eq!(header.subject(), &subject);
    let pulls = Cell::new(0);
    let mut items = Items::new(vec![import("urn:import")], &pulls);
    let (limits, cancel) = (Limits::default(), CancellationToken::default());
    let mut sink = Recorder::default();
    drive(header.emit(&mut items, iri("urn:scope"), &limits, &cancel, &mut sink)).unwrap();
    assert_eq!(
        sink.seen,
        [
            triple(
                subject.clone(),
                RDF,
                "type",
                Term::Iri(iri(&format!("{OWL}Ontology")))
            ),
            ontology(&subject, "imports", "urn:import"),
        ]
    );
}

#[test]
fn rejects_mismatched_blank_identity() {
    let blank = BlankNodeId::try_new(iri("urn:document-scope"), "ontology".to_owned()).unwrap();
    let named = OntologyId::named(iri("urn:ontology"));
    assert_eq!(
        OntologyHeader::try_new(&named, Some(blank)),
        Err(HeaderMapError::UnexpectedBlankNode)
    );
    assert_eq!(
        OntologyHeader::try_new(&OntologyId::anonymous(), None),
        Err(HeaderMapError::MissingBlankNode)
    );
}

#[test]
fn annotations_stream_with_reified_nested_annotations() {
    let header = OntologyHeader::try_new(&OntologyId::named(iri("urn:ontology")), None).unwrap();
    let subject = Subject::Iri(iri("urn:ontology"));
    let label = Literal::string("Header");
    let nested = Annotation::new(iri("urn:source"), AnnotationValue::Iri(iri("urn:origin")));
    let annotation = Annotation::new(iri("urn:label"), AnnotationValue::Literal(label.clone()))
        .with_annotations(AxiomAnnotations::new(vec![nested]));
    let pulls = Cell::new(0);
    let mut items = Items::new(
        vec![HeaderItem::Annotation(annotation), import("urn:import")],
        &pulls,
    );
    let (limits, cancel) = (Limits::default(), CancellationToken::default());
    let mut sink = Recorder::default();
    drive(header.emit(&mut items, iri("urn:scope"), &limits, &cancel, &mut sink)).unwrap();
    let base = Triple::new(subject.clone(), iri("urn:label"), Term::Literal(label));
    assert_eq!(sink.seen[1], base);
    let Subject::BlankNode(reified) = sink.seen[2].subject().clone() else {
        panic!("nested annotation must be reified on a blank node");
    };
    let reified = Subject::BlankNode(reified);
    assert_eq!(
        sink.seen[2..],
        [
            triple(
                reified.clone(),
                RDF,
                "type",
                Term::Iri(iri(&format!("{OWL}Annotation")))
            ),
            triple(
                reified.clone(),
                OWL,
                "annotatedSource",
                Term::Iri(iri("urn:ontology"))
            ),
            triple(
                reified.clone(),
                OWL,
                "annotatedProperty",
                Term::Iri(iri("urn:label"))
            ),
            triple(
                reified.clone(),
                OWL,
                "annotatedTarget",
                base.object().clone()
            ),
            Triple::new(reified, iri("urn:source"), Term::Iri(iri("urn:origin"))),
            ontology(&subject, "imports", "urn:import"),
        ]
    );
}

#[test]
fn structural_annotation_property_is_refused_before_emission() {
    let header = OntologyHeader::try_new(&OntologyId::named(iri("urn:ontology")), None).unwrap();
    let pulls = Cell::new(0);
    let mut items = Items::new(
        vec![HeaderItem::Annotation(Annotation::new(
            iri(&format!("{RDF}type")),
            AnnotationValue::Iri(iri("urn:x")),
        ))],
        &pulls,
    );
    let (limits, cancel) = (Limits::default(), CancellationToken::default());
    let mut sink = Recorder::default();
    let error = drive(header.emit(&mut items, iri("urn:scope"), &limits, &cancel, &mut sink));
    assert!(matches!(
        error,
        Err(HeaderError::Mapping(MappingError::Unsupported(_)))
    ));
    assert_eq!(sink.seen.len(), 1);
}

#[test]
fn source_failure_is_typed() {
    struct Failing;
    impl HeaderItems for Failing {
        type Error = &'static str;
        async fn next(&mut self) -> Result<Option<HeaderItem>, Self::Error> {
            Err("disk")
        }
    }
    let header = OntologyHeader::try_new(&OntologyId::named(iri("urn:ontology")), None).unwrap();
    let (limits, cancel) = (Limits::default(), CancellationToken::default());
    let mut sink = Recorder::default();
    let error = drive(header.emit(&mut Failing, iri("urn:scope"), &limits, &cancel, &mut sink));
    assert!(matches!(error, Err(HeaderError::Source("disk"))));
}

#[test]
fn per_item_budget_lets_an_endless_header_run_until_cancelled() {
    let header = OntologyHeader::try_new(&OntologyId::named(iri("urn:ontology")), None).unwrap();
    let limits = Limits {
        axiom_bytes: (16 << 10).try_into().unwrap(),
        ..Limits::default()
    };
    let cancel = CancellationToken::default();
    let mut sink = Cancelling {
        token: &cancel,
        left: 500,
    };
    let error = run(header.emit(
        &mut Endless(0),
        iri("urn:scope"),
        &limits,
        &cancel,
        &mut sink,
    ));
    assert!(matches!(
        error,
        Err(HeaderError::Mapping(MappingError::Cancelled))
    ));
    assert_eq!(sink.left, 0);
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
