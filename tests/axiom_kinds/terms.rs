//! The names that the samples use.
use iri_rfc3987::Iri;
use owl_structural_model::{ClassExpression, Individual, ObjectPropertyExpression};
use rdf_structural_model::BlankNodeId;

use crate::support::iri;

pub fn integer() -> Iri<String> {
    iri("http://www.w3.org/2001/XMLSchema#integer")
}

pub fn class(name: &str) -> ClassExpression {
    ClassExpression::named(iri(&format!("urn:{name}")))
}

pub fn some(property: &str, filler: &str) -> ClassExpression {
    ClassExpression::object_some_values_from(named(property), class(filler))
}

pub fn named(name: &str) -> ObjectPropertyExpression {
    ObjectPropertyExpression::named(iri(&format!("urn:{name}")))
}

pub fn inverse(name: &str) -> ObjectPropertyExpression {
    ObjectPropertyExpression::inverse_of(iri(&format!("urn:{name}")))
}

pub fn person(name: &str) -> Individual {
    Individual::named(iri(&format!("urn:{name}")))
}

pub fn nobody(label: &str) -> Individual {
    Individual::anonymous(BlankNodeId::try_new(iri("urn:document"), label.to_owned()).unwrap())
}
