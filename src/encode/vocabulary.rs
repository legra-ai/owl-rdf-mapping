//! RDF vocabulary helpers shared by the forward and reverse mappings.
use iri_rfc3987::Iri;
use owl_structural_model::{AnnotationValue, ClassExpression, DataRange};
use rdf_structural_model::{Subject, Term};

use crate::MappingError;

use super::terms::{Name, OWL, RDF, RDFS, name};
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
    matches!(range, DataRange::Datatype(value) if *value == name(RDFS, "Literal"))
}

pub(crate) fn is_owl_thing(expression: &ClassExpression) -> bool {
    matches!(expression, ClassExpression::Named(value) if *value == name(OWL, "Thing"))
}

pub(super) fn annotation_term(value: &AnnotationValue) -> Term {
    match value {
        AnnotationValue::Iri(v) => Term::Iri(v.clone()),
        AnnotationValue::Literal(v) => Term::Literal(v.clone()),
        AnnotationValue::AnonymousIndividual(v) => Term::BlankNode(v.clone()),
    }
}
/// Mapping §3.2.5 Table 16: predicates whose triple is an axiom even when
/// its subject is a blank class expression, data range or property
/// expression. Such an edge is never part of the subject's structure.
pub(crate) fn axiom_predicate(p: &Iri<String>) -> bool {
    Name::any(
        &[
            name(RDFS, "subClassOf"),
            name(OWL, "equivalentClass"),
            name(OWL, "disjointWith"),
            name(OWL, "disjointUnionOf"),
            name(RDFS, "subPropertyOf"),
            name(RDFS, "domain"),
            name(RDFS, "range"),
            name(OWL, "propertyChainAxiom"),
            name(OWL, "hasKey"),
            name(OWL, "equivalentProperty"),
            name(OWL, "propertyDisjointWith"),
        ],
        p,
    )
}
pub(crate) fn structural_predicate(p: &Iri<String>) -> bool {
    Name::any(
        &[
            name(RDF, "type"),
            name(RDF, "first"),
            name(RDF, "rest"),
            name(OWL, "annotatedSource"),
            name(OWL, "annotatedProperty"),
            name(OWL, "annotatedTarget"),
            name(OWL, "onProperty"),
            name(OWL, "onProperties"),
            name(OWL, "intersectionOf"),
            name(OWL, "unionOf"),
            name(OWL, "complementOf"),
            name(OWL, "datatypeComplementOf"),
            name(OWL, "oneOf"),
            name(OWL, "onDatatype"),
            name(OWL, "withRestrictions"),
            name(OWL, "someValuesFrom"),
            name(OWL, "allValuesFrom"),
            name(OWL, "hasValue"),
            name(OWL, "hasSelf"),
            name(OWL, "onClass"),
            name(OWL, "onDataRange"),
            name(OWL, "minCardinality"),
            name(OWL, "maxCardinality"),
            name(OWL, "cardinality"),
            name(OWL, "minQualifiedCardinality"),
            name(OWL, "maxQualifiedCardinality"),
            name(OWL, "qualifiedCardinality"),
            name(OWL, "inverseOf"),
            name(OWL, "propertyChainAxiom"),
            name(OWL, "hasKey"),
            name(OWL, "equivalentClass"),
            name(OWL, "disjointWith"),
            name(OWL, "disjointUnionOf"),
            name(OWL, "members"),
        ],
        p,
    )
}
