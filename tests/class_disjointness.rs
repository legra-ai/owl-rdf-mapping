mod support;

use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, read_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression, OwlLiteral,
};
use rdf_structural_model::{Subject, Term, Triple};
use support::map_axiom;
use support::*;

fn class(name: &str) -> ClassExpression {
    ClassExpression::named(iri(name))
}

fn decode(root: &Triple, rows: Vec<Triple>) -> Result<Axiom, ReadError<std::convert::Infallible>> {
    run(read_axiom(
        root,
        &Graph::new(rows),
        &owl_rdf_mapping::DocumentDeclarations,
        &Limits::default(),
        &CancellationToken::default(),
    ))
}

#[test]
fn class_disjointness_preserves_binary_nary_and_union_rdf_shapes() {
    let annotations = AxiomAnnotations::new(vec![
        Annotation::new(iri("urn:note"), AnnotationValue::Iri(iri("urn:evidence")))
            .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
                iri("urn:detail"),
                AnnotationValue::Literal(OwlLiteral::string("nested")),
            )])),
    ]);
    let operands = vec![
        class("urn:A"),
        ClassExpression::object_complement_of(class("urn:B")),
        class("urn:C"),
    ];
    for (expected, predicate, direct) in [
        (
            Axiom::disjoint_classes(operands[..2].to_vec()).unwrap(),
            vocab(OWL, "disjointWith"),
            false,
        ),
        (
            Axiom::disjoint_classes(operands.clone()).unwrap(),
            vocab(RDF, "type"),
            true,
        ),
        (
            Axiom::disjoint_union(iri("urn:union"), operands).unwrap(),
            vocab(OWL, "disjointUnionOf"),
            false,
        ),
    ] {
        let expected = expected.with_annotations(annotations.clone());
        let output = map_axiom(
            &expected,
            iri("urn:generated"),
            &Limits::default(),
            &CancellationToken::default(),
        )
        .unwrap();
        assert_eq!(output.root.predicate(), &predicate);
        if direct {
            assert_eq!(
                output.root.object(),
                &Term::Iri(vocab(OWL, "AllDisjointClasses"))
            );
            assert!(output.triples.contains(&triple(
                output.root.subject().clone(),
                "urn:",
                "note",
                Term::Iri(iri("urn:evidence"))
            )));
            assert!(
                !output
                    .triples
                    .iter()
                    .any(|row| row.object() == &Term::Iri(vocab(OWL, "Axiom")))
            );
        } else {
            assert!(
                output
                    .triples
                    .iter()
                    .any(|row| row.object() == &Term::Iri(vocab(OWL, "Axiom")))
            );
        }
        assert_eq!(decode(&output.root, output.triples).unwrap(), expected);
    }
}

#[test]
fn all_disjoint_classes_requires_a_blank_descriptor_and_a_nontrivial_list() {
    let named = triple(
        Subject::Iri(iri("urn:bad")),
        RDF,
        "type",
        Term::Iri(vocab(OWL, "AllDisjointClasses")),
    );
    assert!(matches!(
        decode(&named, vec![named.clone()]),
        Err(ReadError::Mapping(MappingError::Malformed(_)))
    ));

    let expected =
        Axiom::disjoint_classes(vec![class("urn:A"), class("urn:B"), class("urn:C")]).unwrap();
    let output = map_axiom(
        &expected,
        iri("urn:generated"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    let mut rows = output.triples;
    let subject = output.root.subject().clone();
    rows.retain(|row| row.subject() != &subject || row.predicate() != &vocab(OWL, "members"));
    rows.push(triple(
        subject,
        OWL,
        "members",
        Term::Iri(vocab(RDF, "nil")),
    ));
    assert!(matches!(
        decode(&output.root, rows),
        Err(ReadError::Mapping(MappingError::Malformed(_)))
    ));
}
