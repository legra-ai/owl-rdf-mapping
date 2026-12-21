//! Declarations supplied by the caller from outside the selected document.
mod support;

use std::convert::Infallible;

use iri_rfc3987::Iri;
use owl_rdf_mapping::{
    CancellationToken, CoveringDeclarations, DeclarationLookup, DeclaredKinds,
    DocumentDeclarations, DocumentReader, Limits, MappingError, ReadError,
    WithoutLeftoverDetection, read_axiom,
};
use owl_structural_model::{Axiom, ClassExpression, EntityKind, Individual};
use rdf_structural_model::{Subject, Term, Triple};
use support::*;

/// An imports-closure stand-in that answers one IRI at a time.
struct Closure {
    lookups: Cell<usize>,
}

impl DeclarationLookup for Closure {
    type Error = Infallible;

    async fn declared_kinds(&self, entity: &Iri<String>) -> Result<DeclaredKinds, Infallible> {
        self.lookups.set(self.lookups.get() + 1);
        Ok(match entity.as_str() {
            "urn:Imported" => DeclaredKinds::empty().with(EntityKind::Class),
            _ => DeclaredKinds::empty(),
        })
    }
}

fn assertion() -> Triple {
    triple(
        Subject::Iri(iri("urn:x")),
        RDF,
        "type",
        Term::Iri(iri("urn:Imported")),
    )
}

#[test]
fn a_class_declared_in_an_import_types_a_class_assertion() {
    let root = assertion();
    let closure = Closure {
        lookups: Cell::new(0),
    };
    let axiom = run(read_axiom(
        &root,
        &Graph::new(vec![root.clone()]),
        &closure,
        &Limits::default(),
        &CancellationToken::default(),
    ))
    .unwrap();
    assert_eq!(
        axiom,
        Axiom::class_assertion(
            ClassExpression::named(iri("urn:Imported")),
            Individual::Named(iri("urn:x")),
        )
    );
    assert!(closure.lookups.get() > 0);
}

#[test]
fn without_external_context_the_same_assertion_is_refused() {
    let root = assertion();
    assert!(matches!(
        run(read_axiom(
            &root,
            &Graph::new(vec![root.clone()]),
            &DocumentDeclarations,
            &Limits::default(),
            &CancellationToken::default(),
        )),
        Err(ReadError::Mapping(MappingError::ClassTyping(_)))
    ));
}

#[test]
fn external_and_local_declarations_are_united_and_conflicts_refused() {
    let root = assertion();
    let rows = vec![
        root.clone(),
        triple(
            Subject::Iri(iri("urn:Imported")),
            RDF,
            "type",
            Term::Iri(vocab(RDFS, "Datatype")),
        ),
    ];
    let closure = Closure {
        lookups: Cell::new(0),
    };
    assert!(matches!(
        run(read_axiom(
            &root,
            &Graph::new(rows),
            &closure,
            &Limits::default(),
            &CancellationToken::default(),
        )),
        Err(ReadError::Mapping(MappingError::ClassTyping(_)))
    ));
}

/// Why the stand-in store of [`Unreachable`] could not answer: an error of
/// the lookup's own, unrelated to the graph reader's.
#[derive(Debug, PartialEq, Eq)]
struct StoreUnreachable(&'static str);

/// A declaration lookup over a store that cannot be reached.
struct Unreachable;

impl DeclarationLookup for Unreachable {
    type Error = StoreUnreachable;

    async fn declared_kinds(&self, _: &Iri<String>) -> Result<DeclaredKinds, StoreUnreachable> {
        Err(StoreUnreachable("closure store"))
    }
}

#[test]
fn a_failed_lookup_is_reported_with_its_own_error_type() {
    let root = assertion();
    // The graph reader cannot fail (`Infallible`); the lookup fails with
    // its own type, and the read names both.
    let failure: ReadError<Infallible, StoreUnreachable> = run(read_axiom(
        &root,
        &Graph::new(vec![root.clone()]),
        &Unreachable,
        &Limits::default(),
        &CancellationToken::default(),
    ))
    .unwrap_err();
    assert!(matches!(
        failure,
        ReadError::Declarations(StoreUnreachable("closure store"))
    ));
    assert_eq!(failure.to_string(), "declaration lookup failed");
}

#[test]
fn a_vouched_lookup_keeps_the_error_type_of_the_lookup_it_wraps() {
    let root = assertion();
    assert!(matches!(
        run(read_axiom(
            &root,
            &Graph::new(vec![root.clone()]),
            &CoveringDeclarations::new(&Unreachable),
            &Limits::default(),
            &CancellationToken::default(),
        )),
        Err(ReadError::Declarations(StoreUnreachable(_)))
    ));
}

#[test]
fn a_failed_lookup_ends_a_document_read_with_its_own_error_type() {
    let graph = WithoutLeftoverDetection::new(Graph::new(vec![assertion()]));
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let mut reader = DocumentReader::new(&graph, &Unreachable, &limits, &cancellation);
    let failure = run(async {
        loop {
            match reader.next().await {
                Ok(Some(_)) => {}
                Ok(None) => break None,
                Err(error) => break Some(error),
            }
        }
    });
    assert!(matches!(
        failure,
        Some(ReadError::Declarations(StoreUnreachable("closure store")))
    ));
}

#[test]
fn an_infallible_lookup_leaves_the_read_error_with_one_parameter() {
    let root = assertion();
    // `ReadError<E>` is `ReadError<E, Infallible>`: nothing to name and no
    // lookup variant to handle for a lookup answered from memory.
    let outcome: Result<_, ReadError<Infallible>> = run(read_axiom(
        &root,
        &Graph::new(vec![root.clone()]),
        &DocumentDeclarations,
        &Limits::default(),
        &CancellationToken::default(),
    ));
    assert!(matches!(outcome, Err(ReadError::Mapping(_))));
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
