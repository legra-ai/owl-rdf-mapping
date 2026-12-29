mod support;

use owl_rdf_mapping::{
    CancellationToken, LimitReached, Limits, MappingError, ReadError, read_axiom,
};
use owl_structural_model::{
    Axiom, ClassExpression, DataRange, FacetRestriction, OwlLiteral, UnaryDataRange,
};
use rdf_structural_model::{Subject, Term};
use support::map_axiom;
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
            range: UnaryDataRange::try_new(range()).unwrap(),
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
fn compound_range_rejects_cycles_and_competing_operators() {
    let axiom = Axiom::DataPropertyRange {
        property: iri("urn:p"),
        range: UnaryDataRange::try_new(DataRange::data_complement_of(DataRange::datatype(iri(
            "http://www.w3.org/2001/XMLSchema#string",
        ))))
        .unwrap(),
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
            &owl_rdf_mapping::DocumentDeclarations,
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
            &owl_rdf_mapping::DocumentDeclarations,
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
        range: UnaryDataRange::try_new(range()).unwrap(),
        annotations: Default::default(),
    };
    let limits = Limits {
        depth: 2,
        ..Limits::default()
    };
    let cancel = CancellationToken::default();
    assert!(matches!(
        map_axiom(&axiom, iri("urn:generated"), &limits, &cancel),
        Err(MappingError::Limit(LimitReached::Depth(2)))
    ));
    let mapped = map_axiom(&axiom, iri("urn:generated"), &Limits::default(), &cancel).unwrap();
    let mut rows = mapped.triples;
    rows.push(declaration("urn:p", "DatatypeProperty"));
    assert!(matches!(
        run(read_axiom(
            &mapped.root,
            &Graph::new(rows),
            &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &cancel
        )),
        Err(ReadError::Mapping(MappingError::Limit(
            LimitReached::Depth(2)
        )))
    ));
}

#[test]
fn datatype_definition_round_trips_with_its_named_head_and_annotations() {
    use owl_structural_model::{Annotation, AnnotationValue, AxiomAnnotations};
    let datatype = iri("urn:defined");
    let expected = Axiom::datatype_definition(datatype.clone(), range()).with_annotations(
        AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:note"),
            AnnotationValue::Literal(OwlLiteral::string("derived")),
        )]),
    );
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    let mapped = map_axiom(&expected, iri("urn:generated"), &limits, &cancellation).unwrap();
    assert_eq!(mapped.root.subject(), &Subject::Iri(datatype.clone()));
    assert_eq!(mapped.root.predicate(), &vocab(OWL, "equivalentClass"));
    assert!(matches!(mapped.root.object(), Term::BlankNode(_)));
    assert!(
        mapped
            .triples
            .iter()
            .any(|row| row.predicate() == &vocab(OWL, "annotatedTarget")
                && row.object() == mapped.root.object())
    );
    assert!(matches!(
        run(read_axiom(
            &mapped.root,
            &Graph::new(mapped.triples.clone()),
            &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &cancellation
        )),
        Err(ReadError::Mapping(MappingError::Malformed(_)))
    ));
    let mut rows = mapped.triples;
    rows.push(triple(
        Subject::Iri(datatype),
        RDF,
        "type",
        Term::Iri(vocab(RDFS, "Datatype")),
    ));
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
    rows.push(declaration("urn:defined", "Class"));
    assert!(matches!(
        run(read_axiom(&mapped.root, &Graph::new(rows), &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &cancellation
        )),
        Err(ReadError::Mapping(MappingError::DatatypeTyping(datatype))) if datatype == "urn:defined"
    ));
}
