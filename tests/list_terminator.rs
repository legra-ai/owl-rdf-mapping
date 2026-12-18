//! Mapping §3, Table 3: every sequence ends in `rdf:nil`. A list whose last
//! `rdf:rest` is another IRI (W3C `New-Feature-Rational-002`/`-003` end in the
//! RDF namespace IRI) is refused with a typed error naming the terminator.
mod support;

use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, read_axiom};
use owl_structural_model::{Axiom, ClassExpression, DataRange, OwlLiteral};
use rdf_structural_model::{Term, Triple};
use support::map_axiom;
use support::*;

const RDF_NAMESPACE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

fn read(root: &Triple, rows: Vec<Triple>) -> Result<Axiom, ReadError<std::convert::Infallible>> {
    run(read_axiom(
        root,
        &Graph::new(rows),
        &owl_rdf_mapping::DocumentDeclarations,
        &Limits::default(),
        &CancellationToken::default(),
    ))
}

/// Replace the `rdf:nil` terminator of every list with `terminator`.
fn terminate_with(rows: Vec<Triple>, terminator: &str) -> Vec<Triple> {
    let nil = Term::Iri(vocab(RDF, "nil"));
    rows.into_iter()
        .map(|row| {
            if row.predicate() == &vocab(RDF, "rest") && row.object() == &nil {
                Triple::new(
                    row.subject().clone(),
                    row.predicate().clone(),
                    Term::Iri(iri(terminator)),
                )
            } else {
                row
            }
        })
        .collect()
}

fn mapped(axiom: &Axiom) -> (Triple, Vec<Triple>) {
    let output = map_axiom(
        axiom,
        iri("urn:generated"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    let mut rows = output.triples;
    rows.push(declaration("urn:p", "DatatypeProperty"));
    (output.root, rows)
}

#[test]
fn data_one_of_list_ending_in_the_rdf_namespace_is_a_typed_refusal() {
    let axiom = Axiom::class_assertion(
        ClassExpression::data_all_values_from(
            vec![iri("urn:p")],
            DataRange::data_one_of(vec![OwlLiteral::string("a"), OwlLiteral::string("b")]).unwrap(),
        )
        .unwrap(),
        owl_structural_model::Individual::Named(iri("urn:a")),
    );
    let (root, rows) = mapped(&axiom);
    assert_eq!(read(&root, rows.clone()).unwrap(), axiom);
    assert!(matches!(
        read(&root, terminate_with(rows, RDF_NAMESPACE)),
        Err(ReadError::Mapping(MappingError::ListTerminator(terminator)))
            if terminator == RDF_NAMESPACE
    ));
}

#[test]
fn class_list_ending_in_an_iri_is_a_typed_refusal() {
    let axiom = Axiom::sub_class_of(
        ClassExpression::named(iri("urn:C")),
        ClassExpression::object_union_of(vec![
            ClassExpression::named(iri("urn:A")),
            ClassExpression::named(iri("urn:B")),
        ])
        .unwrap(),
    );
    let (root, mut rows) = mapped(&axiom);
    for class in ["urn:A", "urn:B", "urn:C"] {
        rows.push(declaration(class, "Class"));
    }
    assert_eq!(read(&root, rows.clone()).unwrap(), axiom);
    assert!(matches!(
        read(&root, terminate_with(rows, "urn:not-nil")),
        Err(ReadError::Mapping(MappingError::ListTerminator(terminator)))
            if terminator == "urn:not-nil"
    ));
}
