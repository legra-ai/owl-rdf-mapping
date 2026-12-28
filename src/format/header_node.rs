//! Which node of an RDF document is its ontology header.

use rdf_structural_model::Subject;

/// The subject of the document's ontology header, once the scan has
/// reached it.
///
/// Triples of this node are the ontology's annotations, its imports and,
/// when the ontology IRI is also used as an individual or carries other
/// statements, axioms. The mapper yields all of them in scan order and the
/// body stream passes them on as they come: ontology annotations and axioms
/// may interleave, and nothing is held back.
#[derive(Debug, Default)]
pub(super) struct HeaderNode {
    subject: Option<Subject>,
}

impl HeaderNode {
    /// Record the subject of the document's ontology header.
    pub(super) fn found(&mut self, subject: &Subject) {
        if self.subject.is_none() {
            self.subject = Some(subject.clone());
        }
    }

    /// Whether `root` is a triple of the ontology node.
    pub(super) fn owns(&self, root: &Subject) -> bool {
        self.subject.as_ref() == Some(root)
    }
}

#[cfg(test)]
mod tests {
    use iri_rfc3987::Iri;
    use rdf_structural_model::Subject;

    use super::HeaderNode;

    fn subject(suffix: &str) -> Subject {
        Subject::Iri(Iri::parse_owned(format!("http://example.org/{suffix}")).unwrap())
    }

    #[test]
    fn the_first_header_names_the_ontology_node() {
        let (node, other) = (subject("o"), subject("second"));
        let mut ontology = HeaderNode::default();
        assert!(!ontology.owns(&node));
        ontology.found(&node);
        ontology.found(&other);
        assert!(ontology.owns(&node));
        assert!(!ontology.owns(&other));
    }
}
