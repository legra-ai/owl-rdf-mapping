//! Rooted subset of W3C Tables 1, 6 and 13, with independent RDF fixtures.
mod support;
use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, read_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression, ObjectPropertyChain,
    ObjectPropertyExpression, SubObjectPropertyExpression,
};
use rdf_structural_model::{BlankNodeId, Literal, Subject, Term, Triple};
use support::map_axiom;
use support::*;
fn some() -> Axiom {
    Axiom::sub_class_of(
        ClassExpression::named(iri("urn:A")),
        ClassExpression::object_some_values_from(
            ObjectPropertyExpression::named(iri("urn:p")),
            ClassExpression::named(iri("urn:B")),
        ),
    )
}
fn mapped(axiom: &Axiom) -> (Triple, Graph<'static>) {
    let result = map_axiom(
        axiom,
        iri("urn:fresh"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    let mut rows = result.triples;
    rows.push(declaration("urn:p", "ObjectProperty"));
    rows.push(declaration("urn:q", "ObjectProperty"));
    rows.push(declaration("urn:super", "ObjectProperty"));
    (result.root, Graph::new(rows))
}
fn decode(root: &Triple, graph: &Graph<'_>) -> Result<Axiom, ReadError<std::convert::Infallible>> {
    run(read_axiom(
        root,
        graph,
        &owl_rdf_mapping::DocumentDeclarations,
        &Limits::default(),
        &CancellationToken::default(),
    ))
}
fn error(result: Result<Axiom, ReadError<std::convert::Infallible>>) -> MappingError {
    match result.unwrap_err() {
        ReadError::Mapping(e) => e,
        ReadError::Access(e) => match e {},
    }
}
#[test]
fn w3c_restriction_fixture_has_exact_three_edges_and_main_triple() {
    let (root, graph) = mapped(&some());
    let node = Subject::try_from(root.object().clone()).unwrap();
    let expected = [
        triple(
            node.clone(),
            RDF,
            "type",
            Term::Iri(vocab(OWL, "Restriction")),
        ),
        triple(node.clone(), OWL, "onProperty", Term::Iri(iri("urn:p"))),
        triple(node, OWL, "someValuesFrom", Term::Iri(iri("urn:B"))),
    ];
    for t in expected {
        assert!(graph.rows.contains(&t));
    }
    assert_eq!(decode(&root, &graph).unwrap(), some());
}
#[test]
fn nested_all_some_and_inverse_properties_roundtrip() {
    let a: Axiom = Axiom::sub_class_of(
        ClassExpression::object_all_values_from(
            ObjectPropertyExpression::inverse_of(iri("urn:p")),
            ClassExpression::named(iri("urn:A")),
        ),
        ClassExpression::object_some_values_from(
            ObjectPropertyExpression::named(iri("urn:q")),
            ClassExpression::object_all_values_from(
                ObjectPropertyExpression::named(iri("urn:p")),
                ClassExpression::named(iri("urn:B")),
            ),
        ),
    );
    let (root, g) = mapped(&a);
    assert_eq!(decode(&root, &g).unwrap(), a);
}
#[test]
fn ordered_repeated_inverse_chain_uses_superproperty_as_subject() {
    let members = vec![
        ObjectPropertyExpression::named(iri("urn:q")),
        ObjectPropertyExpression::inverse_of(iri("urn:p")),
        ObjectPropertyExpression::named(iri("urn:q")),
    ];
    let a: Axiom = Axiom::sub_object_property_of(
        SubObjectPropertyExpression::Chain(ObjectPropertyChain::try_new(members.clone()).unwrap()),
        ObjectPropertyExpression::named(iri("urn:super")),
    );
    let (root, g) = mapped(&a);
    assert_eq!(root.subject(), &Subject::Iri(iri("urn:super")));
    assert_eq!(root.predicate(), &vocab(OWL, "propertyChainAxiom"));
    let Axiom::SubObjectPropertyOf {
        sub_property: SubObjectPropertyExpression::Chain(chain),
        ..
    } = decode(&root, &g).unwrap()
    else {
        panic!("wrong axiom")
    };
    assert_eq!(chain.as_slice(), members);
}
#[test]
fn nested_annotations_share_the_actual_expression_target() {
    let annotation = Annotation::new(
        iri("urn:comment"),
        AnnotationValue::Literal(Literal::string("exact\ntext")),
    )
    .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:source"),
        AnnotationValue::Iri(iri("urn:document")),
    )]));
    let a = some().with_annotations(AxiomAnnotations::new(vec![annotation]));
    let (root, g) = mapped(&a);
    assert!(g.rows.iter().any(|t|t.predicate()==&vocab(OWL,"annotatedTarget")&&t.object()==root.object()));
    assert_eq!(decode(&root, &g).unwrap(), a);
}
#[test]
fn missing_or_conflicting_property_typing_is_rejected() {
    for kinds in [
        vec![],
        vec!["ObjectProperty", "DatatypeProperty"],
        vec!["ObjectProperty", "AnnotationProperty"],
    ] {
        let (root, mut g) = mapped(&some());
        g.rows
            .retain(|t| t.subject() != &Subject::Iri(iri("urn:p")));
        for kind in kinds {
            g.rows.push(declaration("urn:p", kind));
        }
        assert!(matches!(
            error(decode(&root, &g)),
            MappingError::PropertyTyping { .. }
        ));
    }
}
#[test]
fn data_property_does_not_make_an_unknown_filler_a_datatype() {
    let (root, mut graph) = mapped(&some());
    graph
        .rows
        .retain(|t| t.subject() != &Subject::Iri(iri("urn:p")));
    graph.rows.push(declaration("urn:p", "DatatypeProperty"));
    assert!(matches!(
        error(decode(&root, &graph)),
        MappingError::DatatypeTyping(datatype) if datatype == "urn:B"
    ));
}

#[test]
fn explicit_datatype_filler_is_not_invented_as_a_class() {
    let (root, mut g) = mapped(&some());
    g.rows.push(triple(
        Subject::Iri(iri("urn:B")),
        RDF,
        "type",
        Term::Iri(vocab(RDFS, "Datatype")),
    ));
    assert!(matches!(
        error(decode(&root, &g)),
        MappingError::Malformed(_)
    ));
}
#[test]
fn malformed_restriction_predicates_and_cycles_are_rejected() {
    for mode in 0..5 {
        let (root, mut g) = mapped(&some());
        let node = Subject::try_from(root.object().clone()).unwrap();
        match mode {
            0 => g
                .rows
                .retain(|t| !(t.subject() == &node && t.predicate() == &vocab(OWL, "onProperty"))),
            1 => g.rows.push(triple(
                node.clone(),
                OWL,
                "someValuesFrom",
                Term::Iri(iri("urn:C")),
            )),
            2 => g.rows.push(triple(
                node.clone(),
                OWL,
                "allValuesFrom",
                Term::Iri(iri("urn:B")),
            )),
            3 => g.rows.push(triple(
                node.clone(),
                "urn:",
                "unknown",
                Term::Iri(iri("urn:B")),
            )),
            _ => {
                g.rows.retain(|t| {
                    !(t.subject() == &node && t.predicate() == &vocab(OWL, "someValuesFrom"))
                });
                g.rows
                    .push(triple(node.clone(), OWL, "someValuesFrom", term(&node)));
            }
        }
        assert!(decode(&root, &g).is_err());
    }
}
fn blank(label: &str) -> Subject {
    Subject::BlankNode(BlankNodeId::try_new(iri("urn:fixture"), label.to_owned()).unwrap())
}
#[test]
fn chain_list_boundaries_and_malformed_cells_are_rejected() {
    for mode in 0..8 {
        let node = blank("list");
        let mut rows = vec![
            declaration("urn:super", "ObjectProperty"),
            declaration("urn:p", "ObjectProperty"),
        ];
        let root = triple(
            Subject::Iri(iri("urn:super")),
            OWL,
            "propertyChainAxiom",
            if mode == 0 {
                Term::Iri(vocab(RDF, "nil"))
            } else {
                term(&node)
            },
        );
        rows.push(root.clone());
        if mode != 0 {
            rows.push(triple(node.clone(), RDF, "first", Term::Iri(iri("urn:p"))));
            rows.push(triple(
                node.clone(),
                RDF,
                "rest",
                Term::Iri(vocab(RDF, "nil")),
            ));
        }
        match mode {
            2 => rows.retain(|t| t.predicate() != &vocab(RDF, "first")),
            3 => rows.retain(|t| t.predicate() != &vocab(RDF, "rest")),
            4 => rows.push(triple(node.clone(), RDF, "first", Term::Iri(iri("urn:q")))),
            5 => rows.push(triple(node.clone(), RDF, "rest", term(&blank("dangling")))),
            6 => {
                rows.retain(|t| t.predicate() != &vocab(RDF, "rest"));
                rows.push(triple(node.clone(), RDF, "rest", term(&node)));
            }
            7 => {
                rows.retain(|t| t.predicate() != &vocab(RDF, "rest"));
                rows.push(triple(
                    node,
                    RDF,
                    "rest",
                    Term::Literal(Literal::string("bad")),
                ));
            }
            _ => {}
        }
        assert!(decode(&root, &Graph::new(rows)).is_err(), "mode{mode}");
    }
}
#[test]
fn root_missing_and_multiple_annotation_descriptors_fail() {
    let a = some().with_annotations(AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:a"),
        AnnotationValue::Iri(iri("urn:v")),
    )]));
    let (root, mut g) = mapped(&a);
    g.rows.retain(|t| t != &root);
    assert!(decode(&root, &g).is_err());
    let (root, mut g) = mapped(&a);
    let descriptor = g
        .rows
        .iter()
        .find(|t| t.predicate() == &vocab(OWL, "annotatedSource"))
        .unwrap()
        .subject()
        .clone();
    let copy = g
        .rows
        .iter()
        .filter(|t| t.subject() == &descriptor)
        .map(|t| {
            Triple::new(
                blank("duplicate"),
                t.predicate().clone(),
                t.object().clone(),
            )
        })
        .collect::<Vec<_>>();
    g.rows.extend(copy);
    assert!(matches!(
        error(decode(&root, &g)),
        MappingError::Malformed(_)
    ));
}
#[test]
fn unrelated_nested_annotation_descriptor_does_not_poison_main_axiom() {
    let (root, mut g) = mapped(&some());
    let node = blank("unrelated");
    g.rows.extend([
        triple(
            node.clone(),
            RDF,
            "type",
            Term::Iri(vocab(OWL, "Annotation")),
        ),
        triple(node.clone(), OWL, "annotatedSource", term(root.subject())),
        triple(
            node.clone(),
            OWL,
            "annotatedProperty",
            Term::Iri(iri("urn:other")),
        ),
        triple(
            node.clone(),
            OWL,
            "annotatedTarget",
            Term::Iri(iri("urn:v")),
        ),
        triple(
            node,
            "urn:",
            "meta",
            Term::Literal(Literal::string("annotation")),
        ),
    ]);
    assert_eq!(decode(&root, &g).unwrap(), some());
}
#[test]
fn cancellation_after_partial_ready_reads_is_terminal() {
    let (root, mut g) = mapped(&some());
    let token = CancellationToken::default();
    g.cancellation = Some((&token, 3));
    assert_eq!(
        error(run(read_axiom(
            &root,
            &g,
            &owl_rdf_mapping::DocumentDeclarations,
            &Limits::default(),
            &token
        ))),
        MappingError::Cancelled
    );
    assert_eq!(g.polls.get(), 3);
}

#[test]
fn builtin_top_datatype_is_not_a_named_class_without_declaration() {
    let (root, mut g) = mapped(&some());
    let node = Subject::try_from(root.object().clone()).unwrap();
    for t in &mut g.rows {
        if t.subject() == &node && t.predicate() == &vocab(OWL, "someValuesFrom") {
            *t = triple(
                node.clone(),
                OWL,
                "someValuesFrom",
                Term::Iri(vocab(RDFS, "Literal")),
            );
        }
    }
    assert!(matches!(
        error(decode(&root, &g)),
        MappingError::Malformed(_)
    ));
}
