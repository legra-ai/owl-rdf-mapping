//! RDF vocabulary helpers shared by the forward and reverse mappings.
use iri_rfc3987::Iri;
use owl_structural_model::{AnnotationValue, ClassExpression, DataRange};
use rdf_structural_model::{Subject, Term};

use crate::MappingError;

pub(crate) const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub(crate) const OWL: &str = "http://www.w3.org/2002/07/owl#";
pub(crate) const XSD_BOOLEAN: &str = "http://www.w3.org/2001/XMLSchema#boolean";
pub(crate) const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
pub(crate) fn iri(namespace: &str, local: &str) -> Iri<String> {
    Iri::parse_owned(format!("{namespace}{local}")).expect("constant absolute RDF vocabulary")
}
pub(crate) fn term(subject: &Subject) -> Term {
    match subject {
        Subject::Iri(v) => Term::Iri(v.clone()),
        Subject::BlankNode(v) => Term::BlankNode(v.clone()),
        Subject::Extension(v) => match *v {},
    }
}
pub(crate) fn subject(value: &Term) -> Result<Subject, MappingError> {
    Subject::try_from(value.clone()).map_err(|_| MappingError::Malformed("resource required"))
}
pub(crate) fn is_rdfs_literal(range: &DataRange) -> bool {
    matches!(range, DataRange::Datatype(name) if name == &iri(RDFS, "Literal"))
}

pub(crate) fn is_owl_thing(expression: &ClassExpression) -> bool {
    matches!(expression, ClassExpression::Named(name) if name == &iri(OWL, "Thing"))
}

pub(super) fn annotation_term(value: &AnnotationValue) -> Term {
    match value {
        AnnotationValue::Iri(v) => Term::Iri(v.clone()),
        AnnotationValue::Literal(v) => Term::Literal(v.clone()),
        AnnotationValue::AnonymousIndividual(v) => Term::BlankNode(v.clone()),
    }
}
pub(crate) fn structural_predicate(p: &Iri<String>) -> bool {
    [
        iri(RDF, "type"),
        iri(RDF, "first"),
        iri(RDF, "rest"),
        iri(OWL, "annotatedSource"),
        iri(OWL, "annotatedProperty"),
        iri(OWL, "annotatedTarget"),
        iri(OWL, "onProperty"),
        iri(OWL, "onProperties"),
        iri(OWL, "intersectionOf"),
        iri(OWL, "unionOf"),
        iri(OWL, "complementOf"),
        iri(OWL, "datatypeComplementOf"),
        iri(OWL, "oneOf"),
        iri(OWL, "onDatatype"),
        iri(OWL, "withRestrictions"),
        iri(OWL, "someValuesFrom"),
        iri(OWL, "allValuesFrom"),
        iri(OWL, "hasValue"),
        iri(OWL, "hasSelf"),
        iri(OWL, "onClass"),
        iri(OWL, "onDataRange"),
        iri(OWL, "minCardinality"),
        iri(OWL, "maxCardinality"),
        iri(OWL, "cardinality"),
        iri(OWL, "minQualifiedCardinality"),
        iri(OWL, "maxQualifiedCardinality"),
        iri(OWL, "qualifiedCardinality"),
        iri(OWL, "inverseOf"),
        iri(OWL, "propertyChainAxiom"),
        iri(OWL, "hasKey"),
        iri(OWL, "equivalentClass"),
        iri(OWL, "disjointWith"),
        iri(OWL, "disjointUnionOf"),
        iri(OWL, "members"),
    ]
    .contains(p)
}
