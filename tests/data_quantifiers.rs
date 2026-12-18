mod support;

use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, read_axiom};
use owl_structural_model::{Axiom, ClassExpression, DataArity, DataRange};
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
    // The model checks that the range arity equals the property count
    // (owl-structural-model 2.3.34); the RDF mapping names an n-ary datatype by
    // its IRI, and the decoder takes its arity from owl:onProperties.
    let datatype = "urn:triple-datatype";
    let expected = sub(ClassExpression::data_all_values_from(
        vec![iri("urn:p"), iri("urn:q"), iri("urn:p")],
        DataRange::nary_datatype(iri(datatype), DataArity::try_new(3).unwrap()).unwrap(),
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
        triple(
            Subject::Iri(iri(datatype)),
            RDF,
            "type",
            Term::Iri(vocab(RDFS, "Datatype")),
        ),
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

fn blank(label: &str) -> Subject {
    Subject::BlankNode(
        rdf_structural_model::BlankNodeId::try_new(iri("urn:document"), label.to_owned()).unwrap(),
    )
}

#[test]
fn multi_property_quantifier_with_a_unary_only_range_is_malformed() {
    let p = Term::Iri(iri("urn:p"));
    let q = Term::Iri(iri("urn:q"));
    let restriction = blank("r");
    let list = blank("l1");
    let list_tail = blank("l2");
    let range = blank("d");
    let values = blank("v");
    let root = triple(
        Subject::Iri(iri("urn:C")),
        RDFS,
        "subClassOf",
        term(&restriction),
    );
    let rows = vec![
        root.clone(),
        triple(
            restriction.clone(),
            RDF,
            "type",
            Term::Iri(vocab(OWL, "Restriction")),
        ),
        triple(restriction.clone(), OWL, "onProperties", term(&list)),
        triple(restriction, OWL, "someValuesFrom", term(&range)),
        triple(list.clone(), RDF, "first", p),
        triple(list, RDF, "rest", term(&list_tail)),
        triple(list_tail.clone(), RDF, "first", q),
        triple(list_tail, RDF, "rest", Term::Iri(vocab(RDF, "nil"))),
        triple(
            range.clone(),
            RDF,
            "type",
            Term::Iri(vocab(RDFS, "Datatype")),
        ),
        triple(range, OWL, "oneOf", term(&values)),
        triple(
            values.clone(),
            RDF,
            "first",
            Term::Literal(rdf_structural_model::Literal::string("a")),
        ),
        triple(values, RDF, "rest", Term::Iri(vocab(RDF, "nil"))),
        declaration("urn:p", "DatatypeProperty"),
        declaration("urn:q", "DatatypeProperty"),
    ];
    assert!(matches!(
        read(&root, rows),
        Err(ReadError::Mapping(MappingError::Malformed(message))) if message.contains("arity")
    ));
}
