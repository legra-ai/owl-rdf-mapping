//! The ontology IRI and version IRI of an RDF document, from as few of its
//! triples as possible.

use std::{ops::ControlFlow, pin::pin};

use futures_core::Stream;
use futures_util::StreamExt;
use iri_rfc3987::Iri;
use owl_structural_model::{FormatError, OntologyId};
use rdf_structural_model::{Subject, Term, Triple};

use super::{Cause, header::MappedHeader};
use crate::RDF_TYPE;

const ONTOLOGY: &str = "http://www.w3.org/2002/07/owl#Ontology";
const VERSION_IRI: &str = "http://www.w3.org/2002/07/owl#versionIRI";

/// Looks for the node typed `owl:Ontology` and its version IRI.
///
/// The search ends at the first statement about another named node after the
/// statements about the ontology: writers put the header in one place. A
/// version IRI stated further on is missed. If that next node is an ontology
/// too, the document is refused, as it is when it is loaded; a second
/// ontology further on is not noticed here.
#[derive(Debug, Default)]
pub(super) struct NameSearch {
    node: Option<Subject>,
    /// The latest version IRI stated, and of what: it may come before the
    /// type of its node.
    version: Option<(Subject, Iri<String>)>,
}

impl NameSearch {
    /// The name that `triples` give; none if they type no node
    /// `owl:Ontology`, which takes reading all of them.
    pub(super) async fn run<E: Into<Cause>>(
        triples: impl Stream<Item = Result<Triple, E>> + Send,
    ) -> Result<Option<OntologyId>, FormatError> {
        let mut triples = pin!(triples);
        let mut name = Self::default();
        while let Some(triple) = triples.next().await {
            match name.observe(&triple.map_err(FormatError::decode)?) {
                ControlFlow::Continue(()) => {}
                ControlFlow::Break(Ended::OtherNode) => break,
                ControlFlow::Break(Ended::SecondOntology) => {
                    return Err(FormatError::header(MappedHeader::SEVERAL));
                }
            }
        }
        Ok(name.into_id())
    }

    fn observe(&mut self, triple: &Triple) -> ControlFlow<Ended> {
        let subject = triple.subject();
        let is_node = self.node.as_ref() == Some(subject);
        let types_ontology = triple.predicate().as_str() == RDF_TYPE
            && matches!(triple.object(), Term::Iri(kind) if kind.as_str() == ONTOLOGY);
        if self.node.is_some() && !is_node {
            return match subject {
                _ if types_ontology => ControlFlow::Break(Ended::SecondOntology),
                Subject::Iri(_) => ControlFlow::Break(Ended::OtherNode),
                // The value of an annotation of the ontology.
                _ => ControlFlow::Continue(()),
            };
        }
        if types_ontology {
            self.node = Some(subject.clone());
        } else if let (VERSION_IRI, Term::Iri(version)) =
            (triple.predicate().as_str(), triple.object())
        {
            self.version = Some((subject.clone(), version.clone()));
        }
        ControlFlow::Continue(())
    }

    fn into_id(self) -> Option<OntologyId> {
        let node = self.node?;
        let version = self
            .version
            .and_then(|(versioned, version)| (versioned == node).then_some(version));
        Some(match (node, version) {
            (Subject::Iri(name), Some(version)) => OntologyId::versioned(name, version),
            (Subject::Iri(name), None) => OntologyId::named(name),
            _ => OntologyId::anonymous(),
        })
    }
}

/// Why the search ended before the document did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    /// At a statement about another named node.
    OtherNode,
    /// At another ontology.
    SecondOntology,
}

#[cfg(test)]
mod tests {
    use iri_rfc3987::Iri;
    use owl_structural_model::OntologyId;
    use rdf_structural_model::{Subject, Term, Triple};

    use super::{Ended, NameSearch, ONTOLOGY, VERSION_IRI};
    use crate::RDF_TYPE;

    fn iri(value: &str) -> Iri<String> {
        Iri::parse_owned(value.to_owned()).unwrap()
    }

    fn triple(subject: &str, predicate: &str, object: &str) -> Triple {
        Triple::new(
            Subject::Iri(iri(subject)),
            iri(predicate),
            Term::Iri(iri(object)),
        )
    }

    /// The name found, and how many triples it took.
    fn read(triples: &[Triple]) -> (Option<OntologyId>, usize) {
        let mut name = NameSearch::default();
        let read = triples
            .iter()
            .position(|triple| name.observe(triple).is_break())
            .map_or(triples.len(), |position| position + 1);
        (name.into_id(), read)
    }

    #[test]
    fn the_version_may_come_before_or_after_the_type() {
        let typed = triple("ex:o", RDF_TYPE, ONTOLOGY);
        let version = triple("ex:o", VERSION_IRI, "ex:o/1");
        let other = triple("ex:a", "ex:b", "ex:c");
        let expected = Some(OntologyId::versioned(iri("ex:o"), iri("ex:o/1")));
        for triples in [
            [typed.clone(), version.clone(), other.clone()],
            [version, typed.clone(), other.clone()],
        ] {
            assert_eq!(read(&triples), (expected.clone(), 3));
        }
        let unversioned = Some(OntologyId::named(iri("ex:o")));
        assert_eq!(read(&[typed, other.clone(), other]), (unversioned, 2));
    }

    #[test]
    fn a_second_ontology_next_to_the_first_ends_the_search_differently() {
        let mut name = NameSearch::default();
        let typed = |subject| triple(subject, RDF_TYPE, ONTOLOGY);
        assert!(name.observe(&typed("ex:o")).is_continue());
        assert_eq!(
            name.observe(&typed("ex:p")).break_value(),
            Some(Ended::SecondOntology)
        );
    }

    #[test]
    fn a_version_of_another_node_and_a_file_without_ontology_give_nothing() {
        let version = triple("ex:x", VERSION_IRI, "ex:x/1");
        assert_eq!(read(std::slice::from_ref(&version)), (None, 1));
        let typed = triple("ex:o", RDF_TYPE, ONTOLOGY);
        let named = Some(OntologyId::named(iri("ex:o")));
        assert_eq!(read(&[version, typed]), (named, 2));
    }
}
