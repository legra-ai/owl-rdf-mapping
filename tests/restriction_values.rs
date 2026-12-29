//! Independent OWL 2 RDF mapping fixtures for object value and self restrictions.

mod support;

use owl_rdf_mapping::{
    CancellationToken, ExpectedProperty, LimitReached, Limits, MappingError, ReadError, read_axiom,
};
use owl_structural_model::{Axiom, ClassExpression, Individual, ObjectPropertyExpression};
use rdf_structural_model::{BlankNodeId, Literal, Subject, Term, Triple};
use std::num::NonZeroUsize;
use support::map_axiom;
use support::*;

const BOOLEAN: &str = "http://www.w3.org/2001/XMLSchema#boolean";

/// Less than any axiom takes with a term of this many bytes.
const AXIOM: NonZeroUsize = NonZeroUsize::new(1024).unwrap();

fn sub_class(super_class: ClassExpression) -> Axiom {
    Axiom::sub_class_of(ClassExpression::named(iri("urn:SubjectClass")), super_class)
}

fn named_property() -> ObjectPropertyExpression {
    ObjectPropertyExpression::named(iri("urn:p"))
}

fn boolean(lexical: &str) -> Term {
    Term::Literal(Literal::typed(lexical, iri(BOOLEAN)).unwrap())
}

fn fixture(op: &str, value: Term, property_kind: &str) -> (Triple, Graph<'static>) {
    let restriction = BlankNodeId::try_new(iri("urn:fixture"), "restriction".to_owned()).unwrap();
    let root = triple(
        Subject::Iri(iri("urn:SubjectClass")),
        RDFS,
        "subClassOf",
        Term::BlankNode(restriction.clone()),
    );
    let node = Subject::BlankNode(restriction);
    (
        root.clone(),
        Graph::new(vec![
            root,
            declaration("urn:p", property_kind),
            triple(
                node.clone(),
                RDF,
                "type",
                Term::Iri(vocab(OWL, "Restriction")),
            ),
            triple(node.clone(), OWL, "onProperty", Term::Iri(iri("urn:p"))),
            triple(node, OWL, op, value),
        ]),
    )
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

#[test]
fn reads_independent_w3c_named_value_and_self_fixtures() {
    // OWL RDF Mapping Table 13 requires an object property and a named value
    // or the exact RDF literal "true"^^xsd:boolean.
    let (root, graph) = fixture("hasValue", Term::Iri(iri("urn:Alice")), "ObjectProperty");
    assert_eq!(
        decode(&root, &graph).unwrap(),
        sub_class(ClassExpression::object_has_value(
            named_property(),
            Individual::named(iri("urn:Alice")),
        ))
    );
    let (root, graph) = fixture("hasSelf", boolean("true"), "ObjectProperty");
    assert_eq!(
        decode(&root, &graph).unwrap(),
        sub_class(ClassExpression::object_has_self(named_property()))
    );
}

#[test]
fn encodes_value_and_self_restrictions_and_roundtrips_inverse_properties() {
    let inverse = ObjectPropertyExpression::inverse_of(iri("urn:p"));
    for (expression, op, operand) in [
        (
            ClassExpression::object_has_value(inverse.clone(), Individual::named(iri("urn:Alice"))),
            "hasValue",
            Term::Iri(iri("urn:Alice")),
        ),
        (
            ClassExpression::object_has_self(inverse),
            "hasSelf",
            boolean("true"),
        ),
    ] {
        let axiom = sub_class(expression);
        let mapped = map_axiom(
            &axiom,
            iri("urn:fresh"),
            &Limits::default(),
            &CancellationToken::default(),
        )
        .unwrap();
        assert_eq!(mapped.triples.len(), 5);
        let node = Subject::try_from(mapped.root.object().clone()).unwrap();
        assert!(mapped.triples.contains(&triple(node, OWL, op, operand)));
        let mut rows = mapped.triples;
        rows.push(declaration("urn:p", "ObjectProperty"));
        assert_eq!(decode(&mapped.root, &Graph::new(rows)).unwrap(), axiom);
    }
}

#[test]
fn refuses_malformed_self_values_multiple_operators_and_data_property_typing() {
    for term in [boolean("1"), boolean("false"), Term::Iri(iri("urn:bool"))] {
        let (root, graph) = fixture("hasSelf", term, "ObjectProperty");
        assert!(matches!(
            decode(&root, &graph),
            Err(ReadError::Mapping(MappingError::Malformed(
                "canonical owl:hasSelf true literal required"
            )))
        ));
    }
    let (root, mut graph) = fixture("hasValue", Term::Iri(iri("urn:Alice")), "ObjectProperty");
    graph.rows.push(triple(
        Subject::try_from(root.object().clone()).unwrap(),
        OWL,
        "hasSelf",
        boolean("true"),
    ));
    assert!(matches!(
        decode(&root, &graph),
        Err(ReadError::Mapping(MappingError::Malformed(
            "exactly one restriction operator required"
        )))
    ));
    let (root, graph) = fixture("hasValue", Term::Iri(iri("urn:Alice")), "DatatypeProperty");
    assert!(matches!(
        decode(&root, &graph),
        Err(ReadError::Mapping(MappingError::PropertyTyping { .. }))
    ));
}

#[test]
fn bounds_individual_terms_and_rejects_literal_object_has_value() {
    let axiom = sub_class(ClassExpression::object_has_value(
        named_property(),
        Individual::named(iri(&format!("urn:{}", "a".repeat(AXIOM.get())))),
    ));
    let limits = Limits {
        axiom_bytes: AXIOM,
        ..Limits::default()
    };
    assert!(matches!(
        map_axiom(
            &axiom,
            iri("urn:fresh"),
            &limits,
            &CancellationToken::default()
        ),
        Err(MappingError::Limit(LimitReached::AxiomBytes(AXIOM)))
    ));

    let (root, graph) = fixture(
        "hasValue",
        Term::Literal(Literal::string("Alice")),
        "ObjectProperty",
    );
    assert!(matches!(
        decode(&root, &graph),
        Err(ReadError::Mapping(MappingError::Malformed(
            "individual resource required"
        )))
    ));
}

#[test]
fn has_value_preserves_scoped_anonymous_individuals() {
    let blank = BlankNodeId::try_new(iri("urn:source"), "person".to_owned()).unwrap();
    let (root, graph) = fixture("hasValue", Term::BlankNode(blank.clone()), "ObjectProperty");
    let axiom = sub_class(ClassExpression::object_has_value(
        named_property(),
        Individual::anonymous(blank.clone()),
    ));
    assert_eq!(decode(&root, &graph).unwrap(), axiom);
    let output = map_axiom(
        &axiom,
        iri("urn:fresh"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    assert!(
        output
            .triples
            .iter()
            .any(|row| row.predicate() == &vocab(OWL, "hasValue")
                && row.object() == &Term::BlankNode(blank.clone()))
    );
}

#[test]
fn data_has_value_preserves_literal_identity_and_requires_local_data_property_type() {
    let value = Literal::typed("001", iri("http://www.w3.org/2001/XMLSchema#integer")).unwrap();
    let expected = sub_class(ClassExpression::data_has_value(iri("urn:p"), value.clone()));
    let (root, graph) = fixture("hasValue", Term::Literal(value.clone()), "DatatypeProperty");
    assert_eq!(decode(&root, &graph).unwrap(), expected);

    let mapped = map_axiom(
        &expected,
        iri("urn:fresh"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    assert!(mapped.triples.contains(&triple(
        Subject::try_from(mapped.root.object().clone()).unwrap(),
        OWL,
        "hasValue",
        Term::Literal(value),
    )));
    let mut rows = mapped.triples;
    assert!(matches!(
        decode(&mapped.root, &Graph::new(rows.clone())),
        Err(ReadError::Mapping(MappingError::PropertyTyping {
            expected: ExpectedProperty::Data,
            ..
        }))
    ));
    rows.push(declaration("urn:p", "DatatypeProperty"));
    assert_eq!(
        decode(&mapped.root, &Graph::new(rows.clone())).unwrap(),
        expected
    );
    rows.push(declaration("urn:p", "ObjectProperty"));
    assert!(matches!(
        decode(&mapped.root, &Graph::new(rows)),
        Err(ReadError::Mapping(MappingError::PropertyTyping {
            expected: ExpectedProperty::Data,
            ..
        }))
    ));
}

/// The refusal names the property kind the pattern accepts: a literal
/// `owl:hasValue` needs a data property, not an object property.
#[test]
fn literal_has_value_refusal_names_the_data_property_kind() {
    let error = MappingError::property_typing(ExpectedProperty::Data, &iri("urn:p"));
    assert_eq!(
        error.to_string(),
        "data property declaration required or conflicting: urn:p"
    );
}
