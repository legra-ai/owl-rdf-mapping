//! The entities an RDF document declares (Mapping Table 7).

use iri_rfc3987::Iri;
use owl_structural_model::{DeclarationFacts, Entity, EntityKind};
use rdf_structural_model::{Subject, Term, Triple};

use crate::{RDF_TYPE, assertions::declaration_kind};

/// Collects a document's declarations as its triples are read.
#[derive(Debug, Default)]
pub(super) struct DeclarationCollector {
    facts: DeclarationFacts,
}

impl DeclarationCollector {
    /// The entity that `triple` declares and as what: a named subject with a
    /// declaration type.
    pub(super) fn declaration(triple: &Triple) -> Option<(&Iri<String>, EntityKind)> {
        let (Subject::Iri(entity), Term::Iri(kind)) = (triple.subject(), triple.object()) else {
            return None;
        };
        if triple.predicate().as_str() != RDF_TYPE {
            return None;
        }
        Some((entity, declaration_kind(kind)?))
    }

    /// Records `triple` if it is a declaration.
    pub(super) fn observe(&mut self, triple: &Triple) {
        if let Some((entity, kind)) = Self::declaration(triple) {
            self.facts.declare(&Entity::new(kind, entity.clone()));
        }
    }

    pub(super) fn into_facts(self) -> DeclarationFacts {
        self.facts
    }
}

#[cfg(test)]
mod tests {
    use iri_rfc3987::Iri;
    use owl_structural_model::{EntityKind, EntityKinds};
    use rdf_structural_model::{Subject, Term, Triple};

    use super::DeclarationCollector;

    fn iri(value: &str) -> Iri<String> {
        Iri::parse_owned(value.to_owned()).unwrap()
    }

    #[test]
    fn reads_declaration_types_of_named_subjects() {
        let rdf_type = iri("http://www.w3.org/1999/02/22-rdf-syntax-ns#type");
        let typed = |subject: &str, object: &str| {
            Triple::new(
                Subject::Iri(iri(subject)),
                rdf_type.clone(),
                Term::Iri(iri(object)),
            )
        };
        let mut collector = DeclarationCollector::default();
        for triple in [
            typed(
                "http://example.org/o",
                "http://www.w3.org/2002/07/owl#Ontology",
            ),
            typed(
                "http://example.org/p",
                "http://www.w3.org/2002/07/owl#ObjectProperty",
            ),
            typed(
                "http://example.org/p",
                "http://www.w3.org/2002/07/owl#Class",
            ),
            typed("http://example.org/x", "http://example.org/C"),
        ] {
            collector.observe(&triple);
        }
        let facts = collector.into_facts();
        assert_eq!(facts.len(), 1);
        assert_eq!(
            facts.kinds_of(&iri("http://example.org/p")),
            EntityKinds::empty()
                .with(EntityKind::ObjectProperty)
                .with(EntityKind::Class)
        );
    }
}
