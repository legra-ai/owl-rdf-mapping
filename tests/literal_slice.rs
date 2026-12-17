//! Unsupported literal conversions fail explicitly in both directions.
mod support;
use owl_rdf_mapping::{CancellationToken, Limits, MappingError, ReadError, read_axiom};
use owl_structural_model::{Annotation, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression};
use rdf_structural_model::{Literal, Term, Triple};
use support::map_axiom;
use support::*;
fn axiom() -> Axiom {
    Axiom::sub_class_of(
        ClassExpression::named(iri("urn:A")),
        ClassExpression::named(iri("urn:B")),
    )
}

#[test]
fn unsupported_literal_encodings_are_refused_instead_of_misrepresenting_owl2() {
    use rdf_structural_model::{BaseDirection, LanguageTag};
    let values = [
        Literal::typed("text@en", vocab(RDF, "PlainLiteral")).unwrap(),
        Literal::directional(
            "text",
            LanguageTag::try_new("en".to_owned()).unwrap(),
            BaseDirection::Rtl,
        ),
    ];
    for value in values {
        let a = axiom().with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:a"),
            AnnotationValue::Literal(value.clone()),
        )]));
        assert!(matches!(
            map_axiom(
                &a,
                iri("urn:s"),
                &Limits::default(),
                &CancellationToken::default()
            ),
            Err(MappingError::Unsupported(_))
        ));
        let valid = axiom().with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:a"),
            AnnotationValue::Literal(Literal::string("valid")),
        )]));
        let mapped = map_axiom(
            &valid,
            iri("urn:s"),
            &Limits::default(),
            &CancellationToken::default(),
        )
        .unwrap();
        let rows = mapped
            .triples
            .into_iter()
            .map(|t| {
                if t.predicate() == &iri("urn:a") {
                    Triple::new(
                        t.subject().clone(),
                        t.predicate().clone(),
                        Term::Literal(value.clone()),
                    )
                } else {
                    t
                }
            })
            .chain([declaration("urn:p", "ObjectProperty")])
            .collect();
        assert!(matches!(
            run(read_axiom(
                &mapped.root,
                &Graph::new(rows),
                &owl_rdf_mapping::DocumentDeclarations,
                &Limits::default(),
                &CancellationToken::default()
            )),
            Err(ReadError::Mapping(MappingError::Unsupported(_)))
        ));
    }
}
