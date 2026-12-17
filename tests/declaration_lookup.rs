//! Declarations supplied by the caller from outside the selected document.
mod support;

use std::cell::Cell;
use std::convert::Infallible;

use iri_rfc3987::Iri;
use owl_rdf_mapping::{
    CancellationToken, DeclarationLookup, DeclaredKinds, DocumentDeclarations, Limits,
    MappingError, ReadError, read_axiom,
};
use owl_structural_model::{Axiom, ClassExpression, EntityKind, Individual};
use rdf_structural_model::{Subject, Term, Triple};
use support::*;

/// An imports-closure stand-in that answers one IRI at a time.
struct Closure {
    lookups: Cell<usize>,
}

impl DeclarationLookup<Infallible> for Closure {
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
