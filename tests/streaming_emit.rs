//! Forward mapping suspends on every sink write instead of running ahead.
mod support;
use std::{
    convert::Infallible,
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

use owl_rdf_mapping::{CancellationToken, Limits, TripleSink, emit_axiom};
use owl_structural_model::{Axiom, ClassExpression, ObjectPropertyExpression};
use rdf_structural_model::Triple;
use support::iri;

/// Sink that refuses each triple once (back-pressure) before accepting it.
#[derive(Default)]
struct PressureSink {
    accepted: usize,
    blocked: bool,
}
impl TripleSink for PressureSink {
    type Error = Infallible;
    async fn emit(&mut self, _triple: Triple) -> Result<(), Self::Error> {
        std::future::poll_fn(|_| {
            if self.blocked {
                self.blocked = false;
                self.accepted += 1;
                Poll::Ready(Ok(()))
            } else {
                self.blocked = true;
                Poll::Pending
            }
        })
        .await
    }
}

#[test]
fn emit_axiom_waits_for_the_sink_before_forming_the_next_triple() {
    let axiom: Axiom = Axiom::sub_class_of(
        ClassExpression::named(iri("urn:A")),
        ClassExpression::object_some_values_from(
            ObjectPropertyExpression::named(iri("urn:p")),
            ClassExpression::named(iri("urn:B")),
        ),
    );
    let (limits, cancel) = (Limits::default(), CancellationToken::default());
    let mut sink = PressureSink::default();
    let mut polls = 0;
    let root = {
        let mut future = pin!(emit_axiom(
            &axiom,
            iri("urn:s"),
            &limits,
            &cancel,
            &mut sink
        ));
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            match future.as_mut().poll(&mut cx) {
                Poll::Ready(result) => break result.unwrap(),
                Poll::Pending => polls += 1,
            }
        }
    };
    assert_eq!(
        sink.accepted, 4,
        "restriction type, onProperty, someValuesFrom, root"
    );
    assert_eq!(polls, sink.accepted, "one suspension per triple");
    assert_eq!(
        root.predicate().as_str(),
        "http://www.w3.org/2000/01/rdf-schema#subClassOf"
    );
}
