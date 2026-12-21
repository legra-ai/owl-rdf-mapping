//! The ontology headers one document scan met (Mapping §3.1.2).
use std::cmp::Ordering;
use std::fmt;

use rdf_structural_model::Subject;

use crate::MappingError;

/// The node of an ontology header: the subject of an `rdf:type
/// owl:Ontology` triple that no other ontology names through an ontology
/// property (Mapping §3.1.2, Table 4).
///
/// Header nodes are ordered so that a report naming two of them does not
/// depend on the order a graph serves its triples in: IRIs come before
/// blank nodes, IRIs compare as strings, blank nodes by scope and label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OntologyNode(Subject);

impl OntologyNode {
    /// The header node `subject`.
    #[must_use]
    pub const fn new(subject: Subject) -> Self {
        Self(subject)
    }

    /// The node.
    #[must_use]
    pub const fn subject(&self) -> &Subject {
        &self.0
    }
}

impl Ord for OntologyNode {
    fn cmp(&self, other: &Self) -> Ordering {
        match (&self.0, &other.0) {
            (Subject::Iri(left), Subject::Iri(right)) => left.as_str().cmp(right.as_str()),
            (Subject::Iri(_), _) => Ordering::Less,
            (_, Subject::Iri(_)) => Ordering::Greater,
            (Subject::BlankNode(left), Subject::BlankNode(right)) => {
                (left.scope().as_str(), left.label()).cmp(&(right.scope().as_str(), right.label()))
            }
            (Subject::Extension(never), _) | (_, Subject::Extension(never)) => match *never {},
        }
    }
}

impl PartialOrd for OntologyNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for OntologyNode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Subject::Iri(iri) => write!(formatter, "<{}>", iri.as_str()),
            Subject::BlankNode(node) => write!(formatter, "_:{}", node.label()),
            Subject::Extension(never) => match *never {},
        }
    }
}

/// The two least header nodes met so far: enough to say whether the
/// document has exactly one header, and to name two when it has more,
/// whatever their number and the order they were met in.
#[derive(Debug, Default)]
pub(super) struct Headers {
    least: Option<OntologyNode>,
    next: Option<OntologyNode>,
}

impl Headers {
    /// Note the header node `subject`; meeting a node again changes nothing.
    pub(super) fn observe(&mut self, subject: &Subject) {
        let node = OntologyNode::new(subject.clone());
        if self.least.as_ref() == Some(&node) || self.next.as_ref() == Some(&node) {
            return;
        }
        match self.least.take() {
            None => self.least = Some(node),
            Some(least) if node < least => {
                self.next = Some(least);
                self.least = Some(node);
            }
            Some(least) => {
                self.least = Some(least);
                if self.next.as_ref().is_none_or(|next| node < *next) {
                    self.next = Some(node);
                }
            }
        }
    }

    /// Why the document is not an ontology document, when it has no
    /// header or more than one.
    pub(super) fn refusal(&self) -> Option<MappingError> {
        match (&self.least, &self.next) {
            (None, _) => Some(MappingError::MissingOntologyHeader),
            (Some(_), None) => None,
            (Some(first), Some(second)) => Some(MappingError::MultipleOntologyHeaders {
                first: Box::new(first.clone()),
                second: Box::new(second.clone()),
            }),
        }
    }
}
