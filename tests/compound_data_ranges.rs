mod support;

use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, map_axiom, read_axiom};
use owl_structural_model::{Axiom, ClassExpression, DataRange, FacetRestriction, OwlLiteral};
use rdf_structural_model::{Subject, Term};
use support::*;

fn range() -> DataRange {
    let integer = iri("http://www.w3.org/2001/XMLSchema#integer");
    let lexical = OwlLiteral::typed("001", integer.clone()).unwrap();
    let facet = FacetRestriction::new(
        iri("http://www.w3.org/2001/XMLSchema#minInclusive"),
        lexical.clone(),
    );
    DataRange::data_intersection_of(vec![
        DataRange::datatype_restriction(integer.clone(), vec![facet]).unwrap(),
        DataRange::data_complement_of(
            DataRange::data_union_of(vec![
                DataRange::data_one_of(vec![lexical]).unwrap(),
                DataRange::datatype(integer),
            ])
            .unwrap(),
        ),
    ])
    .unwrap()
}

#[test]
fn all_data_range_forms_round_trip_in_property_ranges_and_quantifiers() {
    for axiom in [
        Axiom::DataPropertyRange {
            property: iri("urn:p"),
            range: range(),
            annotations: Default::default(),
        },
        Axiom::sub_class_of(
            ClassExpression::named(iri("urn:C")),
            ClassExpression::data_all_values_from(vec![iri("urn:p")], range()).unwrap(),
        ),
    ] {
        let limits = Limits::default();
        let cancellation = CancellationToken::default();
        let mapped = map_axiom(&axiom, iri("urn:generated"), &limits, &cancellation).unwrap();
        for predicate in [
            "intersectionOf",
            "unionOf",
            "datatypeComplementOf",
            "oneOf",
            "onDatatype",
            "withRestrictions",
        ] {
            assert!(
                mapped
                    .triples
                    .iter()
                    .any(|row| row.predicate() == &vocab(OWL, predicate)),
                "{predicate}"
            );
        }
        assert!(
            mapped
                .triples
                .iter()
                .any(|row| row.predicate().as_str().ends_with("#minInclusive")
                    && matches!(row.object(), Term::Literal(value) if value.lexical() == "001"))
        );
        let mut rows = mapped.triples;
        rows.push(declaration("urn:p", "DatatypeProperty"));
        assert_eq!(
            run(read_axiom(
                &mapped.root,
                &Graph::new(rows),
                &limits,
                &cancellation
            ))
            .unwrap(),
            axiom
        );
    }
}

#[test]
fn compound_range_rejects_cycles_and_competing_operators() {
    let axiom = Axiom::DataPropertyRange {
        property: iri("urn:p"),
        range: DataRange::data_complement_of(DataRange::datatype(iri(
            "http://www.w3.org/2001/XMLSchema#string",
        ))),
        annotations: Default::default(),
    };
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    let mapped = map_axiom(&axiom, iri("urn:generated"), &limits, &cancellation).unwrap();
    let node = Subject::try_from(mapped.root.object().clone()).unwrap();
    let mut rows = mapped.triples;
    rows.push(declaration("urn:p", "DatatypeProperty"));
    let mut competing = rows.clone();
    competing.push(triple(
        node.clone(),
        OWL,
        "unionOf",
        Term::Iri(vocab(RDF, "nil")),
    ));
    assert!(matches!(
        run(read_axiom(
            &mapped.root,
            &Graph::new(competing),
            &limits,
            &cancellation
        )),
        Err(ReadError::Mapping(MappingError::Malformed(_)))
    ));
    rows.retain(|row| row.predicate() != &vocab(OWL, "datatypeComplementOf"));
    rows.push(triple(
        node,
        OWL,
        "datatypeComplementOf",
        mapped.root.object().clone(),
    ));
    assert!(matches!(
        run(read_axiom(
            &mapped.root,
            &Graph::new(rows),
            &limits,
            &cancellation
        )),
        Err(ReadError::Mapping(MappingError::Cycle))
    ));
}

#[test]
fn nested_data_ranges_share_the_existing_depth_budget() {
    let axiom = Axiom::DataPropertyRange {
        property: iri("urn:p"),
        range: range(),
        annotations: Default::default(),
    };
    let limits = Limits {
        max_depth: 2,
        ..Limits::default()
    };
    let cancel = CancellationToken::default();
    assert!(matches!(
        map_axiom(&axiom, iri("urn:generated"), &limits, &cancel),
        Err(MappingError::Limit("depth"))
    ));
    let mapped = map_axiom(&axiom, iri("urn:generated"), &Limits::default(), &cancel).unwrap();
    let mut rows = mapped.triples;
    rows.push(declaration("urn:p", "DatatypeProperty"));
    assert!(matches!(
        run(read_axiom(
            &mapped.root,
            &Graph::new(rows),
            &limits,
            &cancel
        )),
        Err(ReadError::Mapping(MappingError::Limit("depth")))
    ));
}
