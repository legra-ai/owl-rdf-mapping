//! Literal identity and bounded work apply to the positive assertion paths.
mod support;
use owl_rdf_mapping::{
    CancellationToken, Limits, MappingError, ReadError, TripleSink, emit_axiom, read_axiom,
};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression, Individual,
    ObjectPropertyExpression,
};
use rdf_structural_model::{BaseDirection, LanguageTag, Literal, Term, Triple};
use std::num::NonZeroUsize;
use support::map_axiom;
use support::*;
/// Less than any axiom takes with a term of this many bytes.
const AXIOM: NonZeroUsize = NonZeroUsize::new(1024).unwrap();

fn data(value: Literal) -> Axiom {
    Axiom::data_property_assertion(iri("urn:d"), Individual::named(iri("urn:a")), value)
}
fn decode(
    a: &Axiom,
    limits: &Limits,
    token: &CancellationToken,
) -> Result<Axiom, ReadError<std::convert::Infallible>> {
    let mapped = map_axiom(
        a,
        iri("urn:s"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    let mut rows = mapped.triples;
    rows.extend([
        declaration("urn:C", "Class"),
        declaration("urn:p", "ObjectProperty"),
        declaration("urn:d", "DatatypeProperty"),
    ]);
    run(read_axiom(
        &mapped.root,
        &Graph::new(rows),
        &owl_rdf_mapping::DocumentDeclarations,
        limits,
        token,
    ))
}
#[test]
fn data_assertion_literals_preserve_lexical_datatype_and_language_metadata() {
    for value in [
        Literal::typed("001", iri("http://www.w3.org/2001/XMLSchema#integer")).unwrap(),
        Literal::language_tagged(
            "Exact\ntext",
            LanguageTag::try_new("en-US".to_owned()).unwrap(),
        ),
        Literal::typed("custom", iri("urn:custom-datatype")).unwrap(),
    ] {
        let a = data(value.clone());
        let result = decode(&a, &Limits::default(), &CancellationToken::default()).unwrap();
        assert_eq!(result, a);
        let Axiom::DataPropertyAssertion { value: actual, .. } = result else {
            panic!("wrong axiom")
        };
        assert_eq!(actual.lexical(), value.lexical());
        assert_eq!(actual.metadata(), value.metadata());
    }
}
#[test]
fn unsupported_data_literal_encodings_are_refused_on_both_directions() {
    let values = [
        Literal::typed("abc@en", vocab(RDF, "PlainLiteral")).unwrap(),
        Literal::directional(
            "abc",
            LanguageTag::try_new("en".to_owned()).unwrap(),
            BaseDirection::Rtl,
        ),
    ];
    for value in values {
        assert!(matches!(
            map_axiom(
                &data(value.clone()),
                iri("urn:s"),
                &Limits::default(),
                &CancellationToken::default()
            ),
            Err(MappingError::Unsupported(_))
        ));
        let root = Triple::new(
            rdf_structural_model::Subject::Iri(iri("urn:a")),
            iri("urn:d"),
            Term::Literal(value),
        );
        let rows = vec![root.clone(), declaration("urn:d", "DatatypeProperty")];
        assert!(matches!(
            run(read_axiom(
                &root,
                &Graph::new(rows),
                &owl_rdf_mapping::DocumentDeclarations,
                &Limits::default(),
                &CancellationToken::default()
            )),
            Err(ReadError::Mapping(MappingError::Unsupported(_)))
        ));
    }
}
/// `n` as the depth, or as the bytes of one axiom.
fn set(l: &mut Limits, which: usize, n: usize) {
    match which {
        0 => l.depth = n,
        _ => l.axiom_bytes = n.try_into().unwrap(),
    }
}
#[test]
fn every_assertion_path_obeys_exact_forward_and_reverse_resource_thresholds() {
    let axioms = [
        Axiom::class_assertion(
            ClassExpression::named(iri("urn:C")),
            Individual::named(iri("urn:a")),
        ),
        Axiom::object_property_assertion(
            ObjectPropertyExpression::named(iri("urn:p")),
            Individual::named(iri("urn:a")),
            Individual::named(iri("urn:b")),
        ),
        data(Literal::string("value")),
    ];
    for a in axioms {
        for reverse in [false, true] {
            for which in 0..2 {
                let succeeds = |n| {
                    let mut limits = Limits::default();
                    set(&mut limits, which, n);
                    if reverse {
                        decode(&a, &limits, &CancellationToken::default())
                            .map(|_| ())
                            .map_err(|e| match e {
                                ReadError::Mapping(e) => e,
                                ReadError::Access(e) => match e {},
                            })
                    } else {
                        map_axiom(&a, iri("urn:s"), &limits, &CancellationToken::default())
                            .map(|_| ())
                    }
                };
                let mut upper = 1;
                while succeeds(upper).is_err() {
                    upper *= 2;
                    assert!(upper <= 1 << 20);
                }
                let mut low = 0;
                while upper - low > 1 {
                    let middle = low + (upper - low) / 2;
                    if succeeds(middle).is_ok() {
                        upper = middle
                    } else {
                        low = middle
                    }
                }
                assert!(succeeds(upper).is_ok());
                assert!(matches!(succeeds(upper - 1), Err(MappingError::Limit(_))));
            }
        }
    }
}
#[test]
fn annotated_inverse_assertion_reification_tracks_swapped_rdf_endpoints() {
    let annotations = AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:note"),
        AnnotationValue::Literal(Literal::string("source")),
    )]);
    let a: Axiom = Axiom::object_property_assertion(
        ObjectPropertyExpression::inverse_of(iri("urn:p")),
        Individual::named(iri("urn:a")),
        Individual::named(iri("urn:b")),
    )
    .with_annotations(annotations.clone());
    let mapped = map_axiom(
        &a,
        iri("urn:s"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    assert!(
        mapped
            .triples
            .iter()
            .any(|t| t.predicate() == &vocab(OWL, "annotatedSource")
                && t.object() == &Term::Iri(iri("urn:b")))
    );
    assert!(
        mapped
            .triples
            .iter()
            .any(|t| t.predicate() == &vocab(OWL, "annotatedTarget")
                && t.object() == &Term::Iri(iri("urn:a")))
    );
    let expected: Axiom = Axiom::object_property_assertion(
        ObjectPropertyExpression::named(iri("urn:p")),
        Individual::named(iri("urn:b")),
        Individual::named(iri("urn:a")),
    )
    .with_annotations(annotations);
    assert_eq!(
        decode(&a, &Limits::default(), &CancellationToken::default()).unwrap(),
        expected
    );
}
struct Count(usize);
impl TripleSink for Count {
    type Error = std::convert::Infallible;
    async fn emit(&mut self, _t: Triple) -> Result<(), Self::Error> {
        self.0 += 1;
        Ok(())
    }
}
#[test]
fn oversized_assertion_input_and_cancellation_produce_no_sink_writes() {
    let huge = Literal::string("x".repeat(AXIOM.get()));
    let limits = Limits {
        axiom_bytes: AXIOM,
        ..Limits::default()
    };
    let token = CancellationToken::default();
    let mut sink = Count(0);
    assert!(matches!(
        run(emit_axiom(
            &data(huge),
            iri("urn:s"),
            &limits,
            &token,
            &mut sink
        )),
        Err(ReadError::Mapping(MappingError::Limit(_)))
    ));
    assert_eq!(sink.0, 0);
    token.cancel();
    assert!(matches!(
        run(emit_axiom(
            &data(Literal::string("value")),
            iri("urn:s"),
            &Limits::default(),
            &token,
            &mut sink
        )),
        Err(ReadError::Mapping(MappingError::Cancelled))
    ));
    assert_eq!(sink.0, 0);
}
