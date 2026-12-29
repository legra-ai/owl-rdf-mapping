//! Reading, summarizing and opening RDF documents.

use std::pin::pin;

use futures_core::Stream;
use futures_util::StreamExt;
use iri_rfc3987::Iri;
use owl_structural_model::{
    DeclarationContext, DeclarationFacts, DocumentLocation, DocumentSummary, EntityKinds,
    FormatError, OntologyHeader, OntologyId, OpenedDocument,
};
use rdf_structural_model::Triple;

use super::{
    Cause, MappedItems, MappingRefusals, UndeclaredProperties, declarations::DeclarationCollector,
    header::MappedHeader, index::DocumentIndexWriter, mapping::Producer, name::NameSearch,
};
use crate::{Limits, index::MemoryQuadIndex};

/// An ontology document in RDF: what an
/// [`OntologyFormat`](owl_structural_model::OntologyFormat) for an RDF syntax
/// needs beside its codec. [`RdfFormat`](super::RdfFormat) is that format for
/// any codec with a [`TripleFormat`](owl_structural_model::TripleFormat).
///
/// Every function takes the triples of one document as a stream, in any order.
/// For a syntax with named graphs, give the triples of the default graph: only
/// they are the ontology. An error of the stream may be of any type; an error
/// that already is a [`FormatError`] stays as it is, so a codec that knows
/// positions can set them with [`FormatError::at`].
///
/// The mapping needs the triples of a node together, wherever the document
/// states them. [`read`](Self::read) therefore keeps the triples of this one
/// document in memory, in an index with each term once, for at most 2^32
/// different terms. An axiom is made when it is asked for. An index on disk can
/// come later behind the same functions.
#[derive(Debug)]
pub struct RdfDocument {
    index: MemoryQuadIndex,
    header: OntologyHeader,
    declarations: DeclarationFacts,
    location: DocumentLocation,
    limits: Limits,
    undeclared: UndeclaredProperties,
}

impl RdfDocument {
    /// Reads all `triples`, and the ontology header from them.
    ///
    /// # Errors
    ///
    /// Gives the error of `triples`, or one of the kind
    /// [`Header`](owl_structural_model::FormatErrorKind::Header) unless
    /// exactly one node is typed `owl:Ontology`. An `owl:imports` whose object
    /// is no IRI is an error of the kind
    /// [`Refused`](owl_structural_model::FormatErrorKind::Refused), whatever
    /// [`MappingRefusals`] say later: without it the ontology would have one
    /// import fewer. A header beyond the [`Limits`] is one of
    /// the kind [`Limit`](owl_structural_model::FormatErrorKind::Limit).
    pub async fn read<E: Into<Cause>>(
        triples: impl Stream<Item = Result<Triple, E>> + Send,
        location: &DocumentLocation,
    ) -> Result<Self, FormatError> {
        Self::read_within(triples, location, Limits::default()).await
    }

    /// [`read`](Self::read) with other [`Limits`] than the default, for the
    /// header now and for every annotation and axiom later.
    ///
    /// The limits are those of one axiom of this one document. A program that
    /// reads several documents at once gives each its share of its memory.
    /// The index of the document is not part of it.
    ///
    /// # Errors
    ///
    /// The same as [`read`](Self::read).
    pub async fn read_within<E: Into<Cause>>(
        triples: impl Stream<Item = Result<Triple, E>> + Send,
        location: &DocumentLocation,
        limits: Limits,
    ) -> Result<Self, FormatError> {
        let mut triples = pin!(triples);
        let mut graph = DocumentIndexWriter::new();
        while let Some(triple) = triples.next().await {
            graph.insert(triple.map_err(FormatError::decode)?)?;
        }
        let (index, declarations) = graph.finish()?;
        let header = MappedHeader::read(&index, &limits).await?;
        Ok(Self {
            index,
            header,
            declarations,
            location: location.clone(),
            limits,
            undeclared: UndeclaredProperties::default(),
        })
    }

    /// What [`open`](Self::open) does with a property that nothing declares.
    ///
    /// Unless they are refused, [`into_summary`](Self::into_summary) also notes
    /// how the document uses the properties that it does not declare, for the
    /// documents that import it.
    #[must_use]
    pub fn with_undeclared_properties(self, undeclared: UndeclaredProperties) -> Self {
        Self { undeclared, ..self }
    }

    /// The ontology header.
    #[must_use]
    pub const fn header(&self) -> &OntologyHeader {
        &self.header
    }

    /// The header and the entities that the document declares. No axiom is
    /// made for it, so a statement without a meaning in OWL 2 is not noticed
    /// here; [`open`](Self::open) reports it.
    #[must_use]
    pub fn into_summary(mut self) -> DocumentSummary<DeclarationFacts> {
        if let UndeclaredProperties::ReadAsAnnotation(_) = self.undeclared {
            for (property, found) in self.index.undeclared_uses(&self.declarations) {
                self.declarations.note_use(property, found.usage);
            }
        }
        DocumentSummary::new(self.header, self.declarations)
    }

    /// The header, and the ontology annotations and axioms as a stream.
    ///
    /// Terms are typed with the declarations of the document itself and those
    /// that `declarations` has from its imports. `refusals` decides what
    /// happens to a statement that has no meaning in OWL 2. An axiom beyond the
    /// [`Limits`] always ends the stream with an error.
    #[must_use]
    pub fn open<D: DeclarationContext + 'static>(
        self,
        refusals: &MappingRefusals,
        declarations: D,
    ) -> OpenedDocument<MappedItems> {
        // Only guesses need them, and they are not small.
        let declarations_here = match self.undeclared {
            UndeclaredProperties::Refuse => DeclarationFacts::default(),
            UndeclaredProperties::ReadAsAnnotation(_) => self.declarations,
        };
        let items = MappedItems::new(Producer {
            index: self.index,
            declarations: declarations_here,
            context: declarations,
            refusals: refusals.clone(),
            undeclared: self.undeclared,
            location: self.location,
            limits: self.limits,
        });
        OpenedDocument::new(self.header, items)
    }

    /// The name of the ontology, from as few `triples` as possible; `None` if
    /// they type no node `owl:Ontology`.
    ///
    /// It stops at the first statement about another named node after the
    /// statements about the ontology, because writers put the header in one
    /// place. A version IRI stated further on is missed.
    ///
    /// # Errors
    ///
    /// Gives the error of `triples`, or one of the kind
    /// [`Header`](owl_structural_model::FormatErrorKind::Header) when a second
    /// ontology follows the first.
    pub async fn name<E: Into<Cause>>(
        triples: impl Stream<Item = Result<Triple, E>> + Send,
    ) -> Result<Option<OntologyId>, FormatError> {
        NameSearch::run(triples).await
    }

    /// What `triples` declare `term` as. It keeps no triple.
    ///
    /// # Errors
    ///
    /// Gives the error of `triples`.
    pub async fn declared_kinds<E: Into<Cause>>(
        triples: impl Stream<Item = Result<Triple, E>> + Send,
        term: &Iri<String>,
    ) -> Result<EntityKinds, FormatError> {
        let mut triples = pin!(triples);
        let mut kinds = EntityKinds::empty();
        while let Some(triple) = triples.next().await {
            let triple = triple.map_err(FormatError::decode)?;
            if let Some((entity, kind)) = DeclarationCollector::declaration(&triple)
                && entity == term
            {
                kinds = kinds.with(kind);
            }
        }
        Ok(kinds)
    }
}
