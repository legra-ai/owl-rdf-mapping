mod support;

use owl_rdf_mapping::{CancellationToken, Limits, read_axiom};
use owl_structural_model::{Axiom, Cardinality, ClassExpression, UnaryDataRange};
use rdf_structural_model::{Literal, Subject, Term};
use support::map_axiom;
use support::{Graph, OWL, iri, run, vocab};

const XSD: &str = "http://www.w3.org/2001/XMLSchema#";

#[test]
fn qualified_and_unqualified_data_cardinality_use_w3c_rdf_shapes() {
    let cancellation = CancellationToken::default();
    let limits = Limits::default();
    let p = iri("urn:p");
    let property = p.clone();
    let cardinality = Cardinality::try_new("184467440737095516160").unwrap();
    let named = ClassExpression::named(iri("urn:Named"));
    let filler = UnaryDataRange::datatype(vocab(XSD, "integer"));
    let cases = [
        (
            ClassExpression::DataMinCardinality {
                cardinality: cardinality.clone(),
                property: property.clone(),
                range: filler.clone(),
            },
            "minQualifiedCardinality",
            true,
        ),
        (
            ClassExpression::DataMaxCardinality {
                cardinality: cardinality.clone(),
                property: property.clone(),
                range: filler,
            },
            "maxQualifiedCardinality",
            true,
        ),
        (
            ClassExpression::DataExactCardinality {
                cardinality: cardinality.clone(),
                property,
                range: UnaryDataRange::datatype(vocab(
                    "http://www.w3.org/2000/01/rdf-schema#",
                    "Literal",
                )),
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
                .any(|row| row.subject() == &node && row.predicate() == &vocab(OWL, "onDataRange")),
            qualified
        );
        let mut rows = output.triples;
        rows.push(support::triple(
            Subject::Iri(p.clone()),
            support::RDF,
            "type",
            Term::Iri(vocab(OWL, "DatatypeProperty")),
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
