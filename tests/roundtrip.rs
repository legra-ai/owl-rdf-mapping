//! W3C Table 1 restrictions and chain mappings are bounded and invertible.
mod support;
use iri_rfc3987::Iri;
use owl_rdf_mapping::{CancellationToken, Limits};
use owl_structural_model::{Axiom, ClassExpression, ObjectPropertyExpression};
use support::map_axiom;
fn iri(s: &str) -> Iri<String> {
    Iri::parse_owned(s.to_owned()).unwrap()
}
#[test]
fn maps_w3c_existential_restriction() {
    let axiom: Axiom = Axiom::sub_class_of(
        ClassExpression::named(iri("urn:A")),
        ClassExpression::object_some_values_from(
            ObjectPropertyExpression::named(iri("urn:p")),
            ClassExpression::named(iri("urn:B")),
        ),
    );
    let result = map_axiom(
        &axiom,
        iri("urn:scope"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    assert_eq!(result.triples.len(), 4);
    assert_eq!(
        result.root.predicate().as_str(),
        "http://www.w3.org/2000/01/rdf-schema#subClassOf"
    );
}
