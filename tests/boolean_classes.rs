mod support;

use owl_rdf_mapping::{
    CancellationToken, LimitReached, Limits, MappingError, ReadError, read_axiom,
};
use owl_structural_model::{Axiom, ClassExpression, Individual};
use rdf_structural_model::{BlankNodeId, Subject, Term};
use support::map_axiom;
use support::*;

#[test]
fn nested_class_constructors_preserve_their_rdf_shapes_and_scoped_individuals() {
    let blank = BlankNodeId::try_new(iri("urn:document"), "person".into()).unwrap();
    let enumeration = ClassExpression::object_one_of(vec![
        Individual::anonymous(blank.clone()),
        Individual::named(iri("urn:name")),
    ])
    .unwrap();
    let expression = ClassExpression::object_intersection_of(vec![
        ClassExpression::object_complement_of(enumeration),
        ClassExpression::object_union_of(vec![
            ClassExpression::named(iri("urn:A")),
            ClassExpression::named(iri("urn:B")),
        ])
        .unwrap(),
    ])
    .unwrap();
    let expected = Axiom::sub_class_of(ClassExpression::named(iri("urn:C")), expression);
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    let mapped = map_axiom(&expected, iri("urn:generated"), &limits, &cancellation).unwrap();
    let node = Subject::try_from(mapped.root.object().clone()).unwrap();
    assert!(mapped.triples.contains(&triple(
        node.clone(),
        RDF,
        "type",
        Term::Iri(vocab(OWL, "Class"))
    )));
    for predicate in ["intersectionOf", "unionOf", "complementOf", "oneOf"] {
        assert!(
            mapped
                .triples
                .iter()
                .any(|row| row.predicate() == &vocab(OWL, predicate))
        );
    }
    assert!(
        mapped
            .triples
            .iter()
            .any(|row| row.predicate() == &vocab(RDF, "first")
                && row.object() == &Term::BlankNode(blank.clone()))
    );

    let mut rows = mapped.triples;
    assert_eq!(
        run(read_axiom(
            &mapped.root,
            &Graph::new(rows.clone()),
            &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &cancellation
        ))
        .unwrap(),
        expected
    );
    let mut competing = rows.clone();
    competing.push(triple(
        node.clone(),
        OWL,
        "complementOf",
        Term::Iri(iri("urn:A")),
    ));
    assert!(matches!(
        run(read_axiom(
            &mapped.root,
            &Graph::new(competing),
            &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &cancellation
        )),
        Err(ReadError::Mapping(MappingError::Malformed(_)))
    ));
    let limited = Limits {
        depth: 2,
        ..Limits::default()
    };
    assert!(matches!(
        map_axiom(&expected, iri("urn:generated"), &limited, &cancellation),
        Err(MappingError::Limit(LimitReached::Depth(2)))
    ));
    assert!(matches!(
        run(read_axiom(
            &mapped.root,
            &Graph::new(rows.clone()),
            &owl_rdf_mapping::DocumentDeclarations,
            &limited,
            &cancellation
        )),
        Err(ReadError::Mapping(MappingError::Limit(
            LimitReached::Depth(2)
        )))
    ));
    rows.retain(|row| row.subject() != &node || row.predicate() != &vocab(OWL, "intersectionOf"));
    rows.push(triple(
        node,
        OWL,
        "complementOf",
        mapped.root.object().clone(),
    ));
    assert!(matches!(
        run(read_axiom(
            &mapped.root,
            &Graph::new(rows),
            &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &cancellation
        )),
        Err(ReadError::Mapping(MappingError::Cycle))
    ));
}
