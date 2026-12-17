mod support;

use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, read_axiom};
use owl_structural_model::{Axiom, ClassExpression, DataRange};
use rdf_structural_model::{Subject, Term, Triple};
use support::map_axiom;
use support::*;

fn sub(expression: ClassExpression) -> Axiom {
    Axiom::sub_class_of(ClassExpression::named(iri("urn:C")), expression)
}

fn read(root: &Triple, rows: Vec<Triple>) -> Result<Axiom, ReadError<std::convert::Infallible>> {
    run(read_axiom(
        root,
        &Graph::new(rows),
        &owl_rdf_mapping::DocumentDeclarations,
        &Limits::default(),
        &CancellationToken::default(),
    ))
}

#[test]
fn singleton_data_existential_uses_on_property_and_named_datatype() {
    let expression = ClassExpression::data_some_values_from(
        vec![iri("urn:p")],
        DataRange::datatype(iri("urn:datatype")),
    )
    .unwrap();
    let expected = sub(expression);
    let output = map_axiom(
        &expected,
        iri("urn:generated"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    let node = Subject::try_from(output.root.object().clone()).unwrap();
    assert!(output.triples.contains(&triple(
        node.clone(),
        OWL,
        "onProperty",
        Term::Iri(iri("urn:p"))
    )));
    assert!(output.triples.contains(&triple(
        node,
        OWL,
        "someValuesFrom",
        Term::Iri(iri("urn:datatype"))
    )));
    let mut rows = output.triples;
    rows.push(declaration("urn:p", "DatatypeProperty"));
    assert!(matches!(
        read(&output.root, rows.clone()),
        Err(ReadError::Mapping(MappingError::DatatypeTyping(datatype))) if datatype == "urn:datatype"
    ));
    rows.push(triple(
        Subject::Iri(iri("urn:datatype")),
        RDF,
        "type",
        Term::Iri(vocab(RDFS, "Datatype")),
    ));
    assert_eq!(read(&output.root, rows.clone()).unwrap(), expected);
    rows.push(declaration("urn:datatype", "Class"));
    assert!(matches!(
        read(&output.root, rows),
        Err(ReadError::Mapping(MappingError::DatatypeTyping(datatype))) if datatype == "urn:datatype"
    ));
}

#[test]
fn multi_property_data_universal_preserves_order_and_repetition_and_rejects_mixed_fields() {
    // Arity validation belongs to the datatype/profile layer. This checks the RDF
    // syntax and reverse mapping of an ordered multi-position operand.
    let datatype = "http://www.w3.org/2001/XMLSchema#string";
    let expected = sub(ClassExpression::data_all_values_from(
        vec![iri("urn:p"), iri("urn:q"), iri("urn:p")],
        DataRange::datatype(iri(datatype)),
    )
    .unwrap());
    let output = map_axiom(
        &expected,
        iri("urn:generated"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    let node = Subject::try_from(output.root.object().clone()).unwrap();
    let mut tail = output
        .triples
        .iter()
        .find(|row| row.subject() == &node && row.predicate() == &vocab(OWL, "onProperties"))
        .unwrap()
        .object()
        .clone();
    for expected_member in ["urn:p", "urn:q", "urn:p"] {
        let cell = Subject::try_from(tail).unwrap();
        assert!(output.triples.contains(&triple(
            cell.clone(),
            RDF,
            "first",
            Term::Iri(iri(expected_member))
        )));
        tail = output
            .triples
            .iter()
            .find(|row| row.subject() == &cell && row.predicate() == &vocab(RDF, "rest"))
            .unwrap()
            .object()
            .clone();
    }
    assert_eq!(tail, Term::Iri(vocab(RDF, "nil")));

    let list = output
        .triples
        .iter()
        .find(|row| row.subject() == &node && row.predicate() == &vocab(OWL, "onProperties"))
        .unwrap()
        .object()
        .clone();
    let head = Subject::try_from(list.clone()).unwrap();
    let mut rows = output.triples;
    rows.extend([
        declaration("urn:p", "DatatypeProperty"),
        declaration("urn:q", "DatatypeProperty"),
    ]);
    assert_eq!(read(&output.root, rows.clone()).unwrap(), expected);
    let mut cyclic = rows.clone();
    cyclic.retain(|row| row.subject() != &head || row.predicate() != &vocab(RDF, "rest"));
    cyclic.push(triple(head, RDF, "rest", list));
    assert!(matches!(
        read(&output.root, cyclic),
        Err(ReadError::Mapping(MappingError::Cycle))
    ));
    rows.push(triple(node, OWL, "onProperty", Term::Iri(iri("urn:p"))));
    assert!(matches!(
        read(&output.root, rows),
        Err(ReadError::Mapping(MappingError::Malformed(_)))
    ));
}
