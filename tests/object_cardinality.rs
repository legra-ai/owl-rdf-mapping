mod support;

use owl_rdf_mapping::{CancellationToken, Limits, read_axiom};
use owl_structural_model::{Axiom, Cardinality, ClassExpression, ObjectPropertyExpression};
use rdf_structural_model::{Literal, Subject, Term};
use support::map_axiom;
use support::{Graph, OWL, iri, run, vocab};

const XSD: &str = "http://www.w3.org/2001/XMLSchema#";

#[test]
fn qualified_and_unqualified_object_cardinality_use_w3c_rdf_shapes() {
    let cancellation = CancellationToken::default();
    let limits = Limits::default();
    let p = iri("urn:p");
    let property = ObjectPropertyExpression::named(p.clone());
    let cardinality = Cardinality::try_new("184467440737095516160").unwrap();
    let named = ClassExpression::named(iri("urn:Named"));
    let filler = ClassExpression::object_complement_of(named.clone());
    let cases = [
        (
            ClassExpression::ObjectMinCardinality {
                cardinality: cardinality.clone(),
                property: property.clone(),
                filler: Box::new(filler.clone()),
            },
            "minQualifiedCardinality",
            true,
        ),
        (
            ClassExpression::ObjectMaxCardinality {
                cardinality: cardinality.clone(),
                property: property.clone(),
                filler: Box::new(filler),
            },
            "maxQualifiedCardinality",
            true,
        ),
        (
            ClassExpression::ObjectExactCardinality {
                cardinality: cardinality.clone(),
                property,
                filler: Box::new(ClassExpression::named(vocab(OWL, "Thing"))),
            },
            "cardinality",
            false,
        ),
    ];
    for (restriction, predicate, qualified) in cases {
        let axiom = Axiom::sub_class_of(named.clone(), restriction);
        let output = map_axiom(&axiom, iri("urn:generated"), &limits, &cancellation).unwrap();
        let Term::BlankNode(node) = output.root.object() else {
            panic!("expected restriction descriptor");
        };
        let node = Subject::BlankNode(node.clone());
        let number =
            Literal::typed(cardinality.as_str(), vocab(XSD, "nonNegativeInteger")).unwrap();
        assert!(output.triples.iter().any(|row| row.subject() == &node
            && row.predicate() == &vocab(OWL, predicate)
            && row.object() == &Term::Literal(number.clone())));
        assert_eq!(
            output
                .triples
                .iter()
                .any(|row| row.subject() == &node && row.predicate() == &vocab(OWL, "onClass")),
            qualified
        );
        let mut rows = output.triples;
        rows.push(support::triple(
            Subject::Iri(p.clone()),
            support::RDF,
            "type",
            Term::Iri(vocab(OWL, "ObjectProperty")),
        ));
        assert_eq!(
            run(read_axiom(
                &output.root,
                &Graph::new(rows),
                &owl_rdf_mapping::DocumentDeclarations,
                &limits,
                &cancellation
            ))
            .unwrap(),
            axiom
        );
    }
}

#[test]
fn reverse_cardinality_checks_the_literal_value_and_restriction_shape() {
    let property = iri("urn:p");
    let axiom = Axiom::sub_class_of(
        ClassExpression::named(iri("urn:A")),
        ClassExpression::ObjectMinCardinality {
            cardinality: Cardinality::from(2),
            property: ObjectPropertyExpression::named(property.clone()),
            filler: Box::new(ClassExpression::named(vocab(OWL, "Thing"))),
        },
    );
    let cancellation = CancellationToken::default();
    let limits = Limits::default();
    let mapped = map_axiom(&axiom, iri("urn:generated"), &limits, &cancellation).unwrap();
    let mut rows = mapped.triples;
    rows.push(support::triple(
        Subject::Iri(property),
        support::RDF,
        "type",
        Term::Iri(vocab(OWL, "ObjectProperty")),
    ));
    let position = rows
        .iter()
        .position(|row| row.predicate() == &vocab(OWL, "minCardinality"))
        .unwrap();
    let subject = rows[position].subject().clone();
    let read = |rows: &[rdf_structural_model::Triple]| {
        run(read_axiom(
            &mapped.root,
            &Graph::new(rows.to_vec()),
            &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &cancellation,
        ))
    };
    for (datatype, lexical, valid) in [
        ("decimal", "+002.000", true),
        ("unsignedByte", "2", true),
        ("decimal", "2.5", false),
        ("unsignedByte", "256", false),
        ("integer", "-2", false),
        ("double", "2", false),
    ] {
        let value = Literal::typed(lexical, vocab(XSD, datatype)).unwrap();
        rows[position] =
            support::triple(subject.clone(), OWL, "minCardinality", Term::Literal(value));
        if valid {
            assert_eq!(read(&rows).unwrap(), axiom);
        } else {
            assert!(matches!(
                read(&rows),
                Err(owl_rdf_mapping::ReadError::Mapping(
                    owl_rdf_mapping::MappingError::Malformed(_)
                ))
            ));
        }
    }
    let value = Term::Literal(Literal::typed("2", vocab(XSD, "int")).unwrap());
    rows[position] = support::triple(
        subject.clone(),
        OWL,
        "minQualifiedCardinality",
        value.clone(),
    );
    assert!(
        read(&rows).is_err(),
        "qualified restriction is missing onClass"
    );
    rows[position] = support::triple(subject.clone(), OWL, "minCardinality", value.clone());
    rows.push(support::triple(subject, OWL, "maxCardinality", value));
    assert!(read(&rows).is_err(), "two restriction operators");
}
