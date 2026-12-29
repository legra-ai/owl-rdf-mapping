//! The ontology header of an RDF document, as the mapper reads it.

use owl_structural_model::{FormatError, ImportIri, OntologyHeader, OntologyId};
use rdf_structural_model::{GraphName, Subject};

use super::failure::Failure;
use crate::{
    CancellationToken, DocumentDeclarations, DocumentItem, HeaderItem, Limits, MappingError,
    ReadError,
    encode::{OWL, name},
    index::{GraphDocumentReader, IndexedGraph, MemoryQuadIndex, PhaseRank, QuadIndex},
};

/// Reads the header entries the mapper yields first: the ontology, its
/// imports and its annotations. Ontology annotations are not part of the
/// registry's [`OntologyHeader`]; they are items of the body and are passed
/// over here.
pub(super) struct MappedHeader;

impl MappedHeader {
    const ABSENT: &str = "the document must type one node owl:Ontology";
    pub(super) const SEVERAL: &str = "the document must type one node owl:Ontology, not several";

    /// The header of the document indexed in `index`, stopping at the
    /// first entry that is not a triple of the ontology node. An axiom of
    /// that node itself does not end the header: imports may follow it.
    pub(super) async fn read(
        index: &MemoryQuadIndex,
        limits: &Limits,
    ) -> Result<OntologyHeader, FormatError> {
        let graph = IndexedGraph::new(index, GraphName::Default);
        let cancellation = CancellationToken::default();
        let mut reader =
            GraphDocumentReader::new(&graph, &DocumentDeclarations, limits, &cancellation);
        let mut id: Option<(OntologyId, Subject)> = None;
        // bounded: the direct imports of one document.
        let mut imports = Vec::new();
        loop {
            let entry = match reader.next().await {
                Ok(Some(entry)) => entry,
                Ok(None) => break,
                Err(ReadError::Mapping(MappingError::MissingOntologyHeader)) => {
                    return Err(FormatError::header(Self::ABSENT));
                }
                Err(error) => return Err(error.into_format_error()),
            };
            let root = entry.entry().root().subject();
            if id.as_ref().is_some_and(|(_, node)| node != root) {
                // A second header right after the first: the mapper would
                // refuse the document at the end of its body (Mapping
                // §3.1.2 allows exactly one header); refuse it here.
                if matches!(entry.entry().outcome(), Ok(DocumentItem::Ontology(_))) {
                    return Err(FormatError::header(Self::SEVERAL));
                }
                break;
            }
            match entry.entry().outcome() {
                Ok(DocumentItem::Ontology(ontology)) => id = Some((ontology.clone(), root.clone())),
                Ok(DocumentItem::Header(HeaderItem::Import(import))) => {
                    imports.push(ImportIri::new(import.clone()));
                }
                Ok(DocumentItem::Header(HeaderItem::Annotation(_))) => {}
                Ok(DocumentItem::Axiom(_)) if id.is_none() => break,
                Ok(DocumentItem::Axiom(_)) => {}
                // The mapper gives the ontology first, so it found none. That is
                // what is wrong, not that this statement has no meaning.
                Err(error)
                    if id.is_none() && error.is_refusal() && !Self::is_stated(index).await? =>
                {
                    return Err(FormatError::header(Self::ABSENT));
                }
                // Without the type of its node there is no header; an import
                // that is left out would make the closure incomplete; and an
                // error that is no refusal may hide a valid statement.
                Err(error)
                    if id.is_none()
                        || !error.is_refusal()
                        || entry.entry().root().predicate() == name(OWL, "imports") =>
                {
                    return Err(error.clone().into_format_error());
                }
                // Any other statement about the ontology is read again in the
                // body, with the declarations of the imports, and is refused
                // there if it still has no meaning.
                Err(_) => {}
            }
        }
        let (id, _) = id.ok_or_else(|| FormatError::header(Self::ABSENT))?;
        Ok(OntologyHeader::new(id, imports))
    }
    /// Whether any node of the document is typed `owl:Ontology`. Those
    /// statements come first in the index.
    async fn is_stated(index: &MemoryQuadIndex) -> Result<bool, FormatError> {
        let mut entries = index
            .roots(&GraphName::Default)
            .await
            .map_err(Failure::into_format_error)?;
        let first = Iterator::next(&mut entries)
            .transpose()
            .map_err(Failure::into_format_error)?;
        Ok(first.is_some_and(|entry| entry.rank() == PhaseRank::Header))
    }
}
