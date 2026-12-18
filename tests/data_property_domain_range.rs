mod support;

use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, read_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression, UnaryDataRange,
};
use rdf_structural_model::{Subject, Term, Triple};
use support::map_axiom;
use support::*;

const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";

fn root(predicate: &str, target: &str) -> Triple {
    triple(
        Subject::Iri(iri("urn:data")),
        RDFS,
        predicate,
        Term::Iri(iri(target)),
    )
}

fn datatype_declaration(target: &str) -> Triple {
    triple(
        Subject::Iri(iri(target)),
        RDF,
        "type",
        Term::Iri(iri(&format!("{RDFS}Datatype"))),
    )
}

#[test]
fn named_data_domains_and_ranges_round_trip_with_annotations() {
    let cases = [
        (
            Axiom::DataPropertyDomain {
                property: iri("urn:data"),
                domain: ClassExpression::Named(iri("urn:class")),
                annotations: Default::default(),
            },
            root("domain", "urn:class"),
            None,
        ),
        (
            Axiom::DataPropertyRange {
                property: iri("urn:data"),
                range: UnaryDataRange::datatype(iri(XSD_STRING)),
                annotations: Default::default(),
            },
            root("range", XSD_STRING),
            None,
        ),
        (
            Axiom::DataPropertyRange {
                property: iri("urn:data"),
                range: UnaryDataRange::datatype(iri("urn:custom")),
                annotations: Default::default(),
            },
            root("range", "urn:custom"),
            Some(datatype_declaration("urn:custom")),
        ),
    ];
    for (axiom, expected, datatype) in cases {
        let axiom = axiom.with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:note"),
            AnnotationValue::Iri(iri("urn:meaning")),
        )]));
        let limits = Limits::default();
        let cancel = CancellationToken::default();
        let mapped = map_axiom(&axiom, iri("urn:scope"), &limits, &cancel).unwrap();
        assert_eq!(mapped.root, expected);
        let mut rows = mapped.triples;
        rows.push(declaration("urn:data", "DatatypeProperty"));
        rows.extend(datatype);
        assert_eq!(
            run(read_axiom(
                &mapped.root,
                &Graph::new(rows),
                &owl_rdf_mapping::DocumentDeclarations,
                &limits,
                &cancel
            ))
            .unwrap(),
            axiom
        );
    }
}

#[test]
fn reverse_data_range_refuses_missing_and_conflicting_datatype_typing() {
    let limits = Limits::default();
    let cancel = CancellationToken::default();
    let root = root("range", "urn:unknown");
    let property = declaration("urn:data", "DatatypeProperty");
    for extra in [
        vec![],
        vec![
            declaration("urn:unknown", "Class"),
            datatype_declaration("urn:unknown"),
        ],
    ] {
        let mut rows = vec![root.clone(), property.clone()];
        rows.extend(extra);
        assert!(matches!(
            run(read_axiom(&root, &Graph::new(rows), &owl_rdf_mapping::DocumentDeclarations, &limits, &cancel)),
            Err(ReadError::Mapping(MappingError::DatatypeTyping(datatype))) if datatype == "urn:unknown"
        ));
    }
}
