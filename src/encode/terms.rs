//! The RDF, RDFS, and OWL vocabulary the mapping names, parsed once.
//!
//! Every mapping rule names vocabulary IRIs; building each by formatting and
//! parsing on every use dominated reverse mapping. [`iri`] serves a
//! pre-parsed copy, and [`Name`] compares a namespace and local name against
//! an IRI without building one.
use std::sync::LazyLock;

use hashbrown::HashMap;
use iri_rfc3987::Iri;
use rdf_structural_model::Term;

pub(crate) const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub(crate) const OWL: &str = "http://www.w3.org/2002/07/owl#";
pub(crate) const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
pub(crate) const XSD_BOOLEAN: &str = "http://www.w3.org/2001/XMLSchema#boolean";

const RDF_TERMS: &[&str] = &["type", "first", "rest", "nil", "List", "langRange"];
const RDFS_TERMS: &[&str] = &[
    "comment",
    "Datatype",
    "domain",
    "isDefinedBy",
    "label",
    "Literal",
    "range",
    "seeAlso",
    "subClassOf",
    "subPropertyOf",
];
const OWL_TERMS: &[&str] = &[
    "AllDifferent",
    "AllDisjointClasses",
    "AllDisjointProperties",
    "allValuesFrom",
    "annotatedProperty",
    "annotatedSource",
    "annotatedTarget",
    "Annotation",
    "AnnotationProperty",
    "assertionProperty",
    "AsymmetricProperty",
    "Axiom",
    "backwardCompatibleWith",
    "bottomDataProperty",
    "bottomObjectProperty",
    "cardinality",
    "Class",
    "complementOf",
    "DataRange",
    "datatypeComplementOf",
    "DatatypeProperty",
    "deprecated",
    "DeprecatedClass",
    "DeprecatedProperty",
    "differentFrom",
    "disjointUnionOf",
    "disjointWith",
    "distinctMembers",
    "equivalentClass",
    "equivalentProperty",
    "FunctionalProperty",
    "hasKey",
    "hasSelf",
    "hasValue",
    "imports",
    "incompatibleWith",
    "intersectionOf",
    "InverseFunctionalProperty",
    "inverseOf",
    "IrreflexiveProperty",
    "maxCardinality",
    "maxQualifiedCardinality",
    "members",
    "minCardinality",
    "minQualifiedCardinality",
    "NamedIndividual",
    "NegativePropertyAssertion",
    "Nothing",
    "ObjectProperty",
    "onClass",
    "onDataRange",
    "onDatatype",
    "oneOf",
    "onProperties",
    "onProperty",
    "Ontology",
    "OntologyProperty",
    "priorVersion",
    "propertyChainAxiom",
    "propertyDisjointWith",
    "qualifiedCardinality",
    "ReflexiveProperty",
    "Restriction",
    "sameAs",
    "someValuesFrom",
    "sourceIndividual",
    "SymmetricProperty",
    "targetIndividual",
    "targetValue",
    "Thing",
    "topDataProperty",
    "topObjectProperty",
    "TransitiveProperty",
    "unionOf",
    "versionInfo",
    "versionIRI",
    "withRestrictions",
];

/// One pre-parsed vocabulary term, as an IRI and as an RDF term.
struct VocabularyTerm {
    iri: Iri<String>,
    term: Term,
}

impl VocabularyTerm {
    fn parse(namespace: &str, local: &str) -> Self {
        let iri = parse(namespace, local);
        Self {
            term: Term::Iri(iri.clone()),
            iri,
        }
    }
}

/// The namespaces of the pre-parsed vocabulary, in [`TERMS`] order.
const NAMESPACES: [&str; 3] = [RDF, RDFS, OWL];

/// The pre-parsed vocabulary: one table of local names per entry of
/// [`NAMESPACES`]. Immutable once built.
static TERMS: LazyLock<[HashMap<&'static str, VocabularyTerm>; 3]> = LazyLock::new(|| {
    [(RDF, RDF_TERMS), (RDFS, RDFS_TERMS), (OWL, OWL_TERMS)].map(|(namespace, locals)| {
        locals
            .iter()
            .map(|local| (*local, VocabularyTerm::parse(namespace, local)))
            .collect()
    })
});

fn parse(namespace: &str, local: &str) -> Iri<String> {
    Iri::parse_owned(format!("{namespace}{local}")).expect("constant absolute RDF vocabulary")
}

fn listed(namespace: &str, local: &str) -> Option<&'static VocabularyTerm> {
    // A namespace is matched by comparison: three short-circuiting
    // comparisons are cheaper than hashing the namespace.
    let table = NAMESPACES.iter().position(|known| *known == namespace)?;
    TERMS[table].get(local)
}

/// The vocabulary IRI `namespace` + `local`, served from the parsed table.
pub(crate) fn iri(namespace: &str, local: &str) -> Iri<String> {
    listed(namespace, local).map_or_else(|| parse(namespace, local), |term| term.iri.clone())
}

/// The listed vocabulary IRI `namespace` + `local`, borrowed from the
/// parsed table for a probe pattern.
///
/// # Panics
/// When the term is not listed: the mapping only probes listed terms.
pub(crate) fn iri_ref(namespace: &str, local: &str) -> &'static Iri<String> {
    &listed(namespace, local)
        .expect("a probed vocabulary term is listed")
        .iri
}

/// The listed vocabulary IRI `namespace` + `local` as an RDF term,
/// borrowed from the parsed table for a probe pattern.
///
/// # Panics
/// When the term is not listed: the mapping only probes listed terms.
pub(crate) fn term_ref(namespace: &str, local: &str) -> &'static Term {
    &listed(namespace, local)
        .expect("a probed vocabulary term is listed")
        .term
}

/// A vocabulary IRI named by namespace and local name, compared without
/// building it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Name<'a> {
    namespace: &'a str,
    local: &'a str,
}

impl<'a> Name<'a> {
    /// The name `namespace` + `local`.
    pub(crate) const fn new(namespace: &'a str, local: &'a str) -> Self {
        Self { namespace, local }
    }

    /// Whether `value` spells this name.
    pub(crate) fn matches(self, value: &str) -> bool {
        value.len() == self.namespace.len() + self.local.len()
            && value.starts_with(self.namespace)
            && value.ends_with(self.local)
    }

    /// Whether `term` is this IRI.
    pub(crate) fn is_term(self, term: &Term) -> bool {
        matches!(term, Term::Iri(value) if self.matches(value.as_str()))
    }

    /// Whether `value` is one of `names`.
    pub(crate) fn any(names: &[Self], value: &Iri<String>) -> bool {
        names.iter().any(|name| *name == *value)
    }
}

/// Shorthand for [`Name::new`].
pub(crate) const fn name<'a>(namespace: &'a str, local: &'a str) -> Name<'a> {
    Name::new(namespace, local)
}

impl PartialEq<Iri<String>> for Name<'_> {
    fn eq(&self, other: &Iri<String>) -> bool {
        self.matches(other.as_str())
    }
}

impl PartialEq<Name<'_>> for Iri<String> {
    fn eq(&self, other: &Name<'_>) -> bool {
        other.matches(self.as_str())
    }
}

impl PartialEq<Name<'_>> for &Iri<String> {
    fn eq(&self, other: &Name<'_>) -> bool {
        other.matches(self.as_str())
    }
}

impl PartialEq<Name<'_>> for Term {
    fn eq(&self, other: &Name<'_>) -> bool {
        other.is_term(self)
    }
}

impl PartialEq<Name<'_>> for &Term {
    fn eq(&self, other: &Name<'_>) -> bool {
        other.is_term(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn served_terms_equal_parsed_terms() {
        for (namespace, locals) in [(RDF, RDF_TERMS), (RDFS, RDFS_TERMS), (OWL, OWL_TERMS)] {
            for local in locals {
                assert_eq!(iri(namespace, local), parse(namespace, local));
                assert!(name(namespace, local) == parse(namespace, local));
            }
        }
        assert_eq!(iri(OWL, "notInTable"), parse(OWL, "notInTable"));
    }

    #[test]
    fn names_compare_exactly() {
        let thing = parse(OWL, "Thing");
        assert!(thing == name(OWL, "Thing"));
        assert!(thing != name(OWL, "Thin"));
        assert!(thing != name(RDFS, "Thing"));
        assert!(name(OWL, "Thing").is_term(&Term::Iri(thing)));
    }
}
