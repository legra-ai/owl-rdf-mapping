//! A complete format for RDF/XML. For another RDF syntax only `triples`
//! differs.

use futures_core::Stream;
use iri_rfc3987::Iri;
use owl_rdf_mapping::{Limits, MappedItems, MappingRefusals, RdfDocument};
use owl_structural_model::{
    DeclarationContext, DeclarationFacts, DocumentBytes, DocumentSummary, DocumentSyntax,
    EntityKinds, FormatError, FormatInput, OntologyFormat, OntologyId, OpenedDocument,
};
use rdf_structural_model::Triple;
use rdf_xml_codec::{Config, RdfXmlReader};
use tokio::io::BufReader;

/// Reads RDF/XML.
#[derive(Debug, Clone, Default)]
pub struct RdfXmlFormat {
    refusals: MappingRefusals,
    limits: Limits,
}

impl RdfXmlFormat {
    /// What happens to a statement without a meaning in OWL 2; it is an error
    /// by default.
    pub fn with_refusals(refusals: MappingRefusals) -> Self {
        Self {
            refusals,
            ..Self::default()
        }
    }

    /// How deep and how large one axiom may be. A program that opens several
    /// documents at once gives each its share of the memory.
    pub fn with_limits(self, limits: Limits) -> Self {
        Self { limits, ..self }
    }

    async fn triples<S: DocumentBytes + 'static>(
        input: &mut FormatInput<'_, S>,
    ) -> Result<impl Stream<Item = Result<Triple, FormatError>> + Send + use<S>, FormatError> {
        let iri = input.location().iri().clone();
        let config = Config::new(iri.clone(), iri, input.held_bytes());
        let bytes = BufReader::new(input.read().await?);
        // Boxed, because `try_unfold` moves its state at every triple.
        let reader = Box::new(RdfXmlReader::new(bytes, config));
        Ok(futures_util::stream::try_unfold(
            reader,
            async |mut reader| match reader.next_triple().await {
                Ok(triple) => Ok(triple.map(|triple| (triple, reader))),
                Err(error) => Err(FormatError::decode(error).at(reader.error_position())),
            },
        ))
    }
}

impl OntologyFormat for RdfXmlFormat {
    type Items<S, D>
        = MappedItems
    where
        S: DocumentBytes + 'static,
        D: DeclarationContext + 'static;

    fn reads(&self, syntax: DocumentSyntax) -> bool {
        syntax == DocumentSyntax::RdfXml
    }

    async fn open<S, D>(
        &self,
        mut input: FormatInput<'_, S>,
        declarations: D,
    ) -> Result<OpenedDocument<MappedItems>, FormatError>
    where
        S: DocumentBytes + 'static,
        D: DeclarationContext + 'static,
    {
        let triples = Self::triples(&mut input).await?;
        let document = RdfDocument::read_within(triples, input.location(), self.limits).await?;
        Ok(document.open(&self.refusals, declarations))
    }

    // The rest is optional. It is faster than what the trait provides, which
    // makes every axiom to answer the same questions.

    async fn summarize<S: DocumentBytes + 'static>(
        &self,
        mut input: FormatInput<'_, S>,
    ) -> Result<DocumentSummary<DeclarationFacts>, FormatError> {
        let triples = Self::triples(&mut input).await?;
        let document = RdfDocument::read_within(triples, input.location(), self.limits).await?;
        Ok(document.into_summary())
    }

    async fn name<S: DocumentBytes + 'static>(
        &self,
        mut input: FormatInput<'_, S>,
    ) -> Result<Option<OntologyId>, FormatError> {
        RdfDocument::name(Self::triples(&mut input).await?).await
    }

    async fn declared_kinds<S: DocumentBytes + 'static>(
        &self,
        mut input: FormatInput<'_, S>,
        term: &Iri<String>,
    ) -> Result<EntityKinds, FormatError> {
        RdfDocument::declared_kinds(Self::triples(&mut input).await?, term).await
    }
}
