use iri_rfc3987::Iri;
use owl_structural_model::OntologyId;
use rdf_structural_model::{BlankNodeId, Subject, Term, Triple};

use crate::{RDF_TYPE, vocabulary};

const OWL_ONTOLOGY: &str = "http://www.w3.org/2002/07/owl#Ontology";
const OWL_VERSION_IRI: &str = "http://www.w3.org/2002/07/owl#versionIRI";
const OWL_IMPORTS: &str = "http://www.w3.org/2002/07/owl#imports";

/// The supplied blank node does not match the ontology identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HeaderMapError {
    #[error("anonymous ontology mapping requires a caller-supplied blank node")]
    MissingBlankNode,
    #[error("a named ontology cannot use a blank node as its RDF subject")]
    UnexpectedBlankNode,
}

/// Map only the ontology identity and direct import IRIs to RDF header triples.
///
/// A named ontology uses its ontology IRI as the subject. For an anonymous
/// ontology the caller provides a fresh scoped blank node distinct from other
/// nodes in the destination graph. Imports are pulled individually after the
/// identity triples, so callers can await delivery before requesting the next
/// row. This operation leaves graph selection, annotations, axioms and import
/// resolution to their callers.
///
/// Follows Table 1 of [OWL 2 Mapping to RDF Graphs, Second Edition].
///
/// [OWL 2 Mapping to RDF Graphs, Second Edition]: https://www.w3.org/TR/2012/REC-owl2-mapping-to-rdf-20121211/#Mapping_from_the_Structural_Specification_to_RDF_Graphs
pub fn map_ontology_header<I>(
    identity: &OntologyId,
    anonymous_subject: Option<&BlankNodeId>,
    imports: I,
) -> Result<impl Iterator<Item = Triple> + use<I>, HeaderMapError>
where
    I: IntoIterator<Item = Iri<String>>,
{
    let subject = match (identity.ontology_iri(), anonymous_subject) {
        (Some(iri), None) => Subject::Iri(iri.clone()),
        (None, Some(blank)) => Subject::BlankNode(blank.clone()),
        (None, None) => return Err(HeaderMapError::MissingBlankNode),
        (Some(_), Some(_)) => return Err(HeaderMapError::UnexpectedBlankNode),
    };

    let ontology_type = std::iter::once_with(|| (vocabulary(RDF_TYPE), vocabulary(OWL_ONTOLOGY)));
    let version = identity
        .version_iri()
        .cloned()
        .into_iter()
        .map(|iri| (vocabulary(OWL_VERSION_IRI), iri));
    let imports = imports
        .into_iter()
        .map(|iri| (vocabulary(OWL_IMPORTS), iri));
    Ok(ontology_type
        .chain(version)
        .chain(imports)
        .map(move |(predicate, object)| Triple::new(subject.clone(), predicate, Term::Iri(object)))
        .fuse())
}
