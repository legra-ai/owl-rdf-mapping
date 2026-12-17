//! Root selection for the document reader (Mapping §3): what a subject
//! node is and how each of its triples is treated.
use crate::Row;
use crate::encode::{OWL, RDF, RDFS, axiom_predicate, name, structural_predicate};
use iri_rfc3987::Iri;
use rdf_structural_model::Term;

const XSD: &str = "http://www.w3.org/2001/XMLSchema#";

/// What a subject node is, judged from its own outgoing triples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Role {
    /// The subject of `rdf:type owl:Ontology`.
    Ontology,
    /// An ontology another ontology names through an ontology property
    /// (Mapping §3.1.2 Table 4): not a header. Table 5 removes its
    /// `rdf:type owl:Ontology` triple; its other triples are axioms.
    ReferencedOntology,
    /// An `owl:Axiom`/`owl:Annotation` reification descriptor.
    Descriptor,
    /// The blank node of an n-ary axiom form, with its type.
    NaryAxiom(Iri<String>),
    /// A blank class expression, data range, list, or inverse property.
    Structural,
    /// A named resource or an anonymous individual.
    Resource,
}

/// How the document reader treats one triple.
pub(super) enum Selection {
    OntologyRoot,
    HeaderRoot,
    AxiomRoot,
    /// Part of another item's root, consumed by that item's decode.
    Consumed,
    /// Removed by Mapping §3.1.2 Table 5 with no item of its own: the type
    /// triple of an ontology another ontology names.
    Dropped,
}

impl Role {
    const NARY_TYPES: [&'static str; 4] = [
        "AllDisjointClasses",
        "AllDisjointProperties",
        "AllDifferent",
        "NegativePropertyAssertion",
    ];
    const STRUCTURAL_TYPES: [(&'static str, &'static str); 6] = [
        (OWL, "Restriction"),
        (OWL, "Class"),
        (RDFS, "Datatype"),
        (RDF, "List"),
        (OWL, "Axiom"),
        (OWL, "Annotation"),
    ];
    /// The constraining facets of the OWL 2 datatype map (Structural
    /// Specification §4): XSD facets and `rdf:langRange`. A blank node
    /// carrying one is a facet descriptor of a datatype restriction.
    fn is_facet(predicate: &Iri<String>) -> bool {
        const FACETS: [&str; 11] = [
            "length",
            "minLength",
            "maxLength",
            "pattern",
            "minInclusive",
            "minExclusive",
            "maxInclusive",
            "maxExclusive",
            "totalDigits",
            "fractionDigits",
            "langRange",
        ];
        let local = predicate.as_str().strip_prefix(XSD).or_else(|| {
            predicate
                .as_str()
                .strip_prefix(RDF)
                .filter(|local| *local == "langRange")
        });
        local.is_some_and(|local| FACETS.contains(&local))
    }

    /// Mapping §3: which triples start an item and which belong to the
    /// structure of another item's root.
    pub(super) fn select(&self, triple: &Row<'_>) -> Selection {
        let typed = |ns: &str, local: &str| {
            triple.predicate() == name(RDF, "type") && triple.object() == name(ns, local)
        };
        match self {
            Self::Ontology if typed(OWL, "Ontology") => Selection::OntologyRoot,
            Self::Ontology => Selection::HeaderRoot,
            Self::ReferencedOntology if typed(OWL, "Ontology") => Selection::Dropped,
            Self::ReferencedOntology => Selection::AxiomRoot,
            Self::Descriptor => Selection::Consumed,
            Self::NaryAxiom(kind)
                if triple.predicate() == name(RDF, "type")
                    && triple.object() == &Term::Iri(kind.clone()) =>
            {
                Selection::AxiomRoot
            }
            Self::NaryAxiom(_) => Selection::Consumed,
            Self::Structural
                if axiom_predicate(triple.predicate())
                    || matches!(triple.object(), Term::Iri(kind)
                        if triple.predicate() == name(RDF, "type")
                            && crate::assertions::characteristic_type(kind).is_some()) =>
            {
                Selection::AxiomRoot
            }
            Self::Structural => Selection::Consumed,
            Self::Resource => Selection::AxiomRoot,
        }
    }
}

/// Facts about a blank node gathered in one streaming pass.
#[derive(Default)]
pub(super) struct Evidence {
    descriptor: bool,
    nary: Option<Iri<String>>,
    structural: bool,
}

impl Evidence {
    pub(super) fn observe(&mut self, row: &Row<'_>) {
        let predicate = row.predicate();
        if predicate == name(OWL, "annotatedSource") {
            self.descriptor = true;
        } else if predicate == name(RDF, "type") {
            if let Term::Iri(kind) = row.object() {
                if let Some(local) = kind.as_str().strip_prefix(OWL)
                    && Role::NARY_TYPES.contains(&local)
                {
                    self.nary = Some(kind.clone());
                }
                if Role::STRUCTURAL_TYPES
                    .iter()
                    .any(|(ns, local)| kind == name(ns, local))
                {
                    self.structural = true;
                }
            }
        } else if (structural_predicate(predicate) && !axiom_predicate(predicate))
            || Role::is_facet(predicate)
        {
            self.structural = true;
        }
    }

    pub(super) fn role(self) -> Role {
        if self.descriptor {
            Role::Descriptor
        } else if let Some(kind) = self.nary {
            Role::NaryAxiom(kind)
        } else if self.structural {
            Role::Structural
        } else {
            Role::Resource
        }
    }
}
