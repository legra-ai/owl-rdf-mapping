//! What an RDF codec has to supply, for RDF/XML.

use std::num::NonZeroU64;

use owl_structural_model::{
    DocumentBytes, DocumentSyntax, FormatError, FormatInput, PassedOver, TripleFormat, TripleReader,
};
use rdf_structural_model::Triple;
use rdf_xml_codec::{Config, RdfXmlReader};
use tokio::io::{AsyncRead, BufReader};

/// Reads RDF/XML.
#[derive(Debug, Clone, Copy, Default)]
pub struct RdfXmlTriples;

/// The triples of one RDF/XML document.
pub struct Triples<R>(RdfXmlReader<BufReader<R>>);

impl TripleFormat for RdfXmlTriples {
    type Triples<S>
        = Triples<S::Reader>
    where
        S: DocumentBytes + 'static;

    fn reads(&self, syntax: DocumentSyntax) -> bool {
        syntax == DocumentSyntax::RdfXml
    }

    async fn triples<S: DocumentBytes + 'static>(
        &self,
        input: &mut FormatInput<'_, S>,
    ) -> Result<Self::Triples<S>, FormatError> {
        let iri = input.location().iri().clone();
        let config = Config::new(iri.clone(), iri, input.held_bytes());
        let bytes = BufReader::new(input.read().await?);
        Ok(Triples(RdfXmlReader::new(bytes, config)))
    }
}

impl<R: AsyncRead + Send + Unpin> TripleReader for Triples<R> {
    async fn next_triple(&mut self) -> Result<Option<Triple>, FormatError> {
        match self.0.next_triple().await {
            Ok(triple) => Ok(triple),
            Err(error) => Err(FormatError::decode(error).at(self.0.error_position())),
        }
    }

    /// RDF/XML has no named graphs.
    fn passed_over(&self) -> PassedOver {
        PassedOver::NOTHING
    }
}

/// The same reader, as if a codec had left out statements of named graphs.
#[derive(Debug, Clone, Copy)]
pub struct WithNamedGraphs(pub NonZeroU64);

pub struct PartOf<R>(Triples<R>, NonZeroU64);

impl TripleFormat for WithNamedGraphs {
    type Triples<S>
        = PartOf<S::Reader>
    where
        S: DocumentBytes + 'static;

    fn reads(&self, syntax: DocumentSyntax) -> bool {
        RdfXmlTriples.reads(syntax)
    }

    async fn triples<S: DocumentBytes + 'static>(
        &self,
        input: &mut FormatInput<'_, S>,
    ) -> Result<Self::Triples<S>, FormatError> {
        Ok(PartOf(RdfXmlTriples.triples(input).await?, self.0))
    }
}

impl<R: AsyncRead + Send + Unpin> TripleReader for PartOf<R> {
    fn next_triple(&mut self) -> impl Future<Output = Result<Option<Triple>, FormatError>> + Send {
        self.0.next_triple()
    }

    fn passed_over(&self) -> PassedOver {
        PassedOver::NOTHING.with_named_graph_statements(self.1.get())
    }
}
