mod support;

use owl_rdf_mapping::{CancellationToken, Limits, MappingError, map_axiom};
use owl_structural_model::{Axiom, AxiomAnnotations, ClassExpression, ObjectPropertyExpression};
use rdf_structural_model::{Subject, Term};
use support::{RDFS, iri, triple};

fn axiom(domain: bool, property: ObjectPropertyExpression, class: ClassExpression) -> Axiom {
    let annotations = AxiomAnnotations::empty();
    if domain {
        Axiom::ObjectPropertyDomain {
            property,
            domain: class,
            annotations,
        }
    } else {
        Axiom::ObjectPropertyRange {
            property,
            range: class,
            annotations,
        }
    }
}

#[test]
fn maps_named_property_domains_and_ranges_to_the_rdfs_schema_predicates() {
    for (is_domain, predicate) in [(true, "domain"), (false, "range")] {
        let axiom = axiom(
            is_domain,
            ObjectPropertyExpression::named(iri("urn:property")),
            ClassExpression::named(iri("urn:class")),
        );
        let mapped = map_axiom(
            &axiom,
            iri("urn:fixture"),
            &Limits::default(),
            &CancellationToken::default(),
        )
        .unwrap();
        let expected = triple(
            Subject::Iri(iri("urn:property")),
            RDFS,
            predicate,
            Term::Iri(iri("urn:class")),
        );
        assert_eq!(mapped.root, expected);
        assert_eq!(mapped.triples, [expected]);
    }
}

#[test]
fn observes_the_input_byte_budget_for_named_domain_and_range_operands() {
    let axiom = axiom(
        true,
        ObjectPropertyExpression::named(iri(&format!("urn:{}", "p".repeat(128)))),
        ClassExpression::named(iri("urn:class")),
    );
    let limits = Limits {
        max_term_bytes: 64,
        ..Default::default()
    };
    assert!(matches!(
        map_axiom(
            &axiom,
            iri("urn:fixture"),
            &limits,
            &CancellationToken::default(),
        ),
        Err(MappingError::Limit("term bytes"))
    ));
}

#[test]
fn reports_inverse_properties_and_complex_classes_as_unsupported() {
    for axiom in [
        axiom(
            true,
            ObjectPropertyExpression::inverse_of(iri("urn:property")),
            ClassExpression::named(iri("urn:class")),
        ),
        axiom(
            false,
            ObjectPropertyExpression::named(iri("urn:property")),
            ClassExpression::ObjectComplementOf(Box::new(ClassExpression::named(iri("urn:class")))),
        ),
    ] {
        assert!(matches!(
            map_axiom(
                &axiom,
                iri("urn:fixture"),
                &Limits::default(),
                &CancellationToken::default(),
            ),
            Err(MappingError::Unsupported(
                "domain or range requires a named property and class"
            ))
        ));
    }
}
