//! An ontology format of an RDF codec.

use futures_core::Stream;
use futures_util::stream;
use iri_rfc3987::Iri;
use owl_structural_model::{
    DeclarationContext, DeclarationFacts, DocumentBytes, DocumentSummary, DocumentSyntax,
    EntityKinds, FormatError, FormatErrorKind, FormatInput, OntologyFormat, OntologyId,
    OpenedDocument, PassedOver, TripleFormat, TripleReader,
};
use rdf_structural_model::Triple;

use super::{MappedItems, MappingRefusals, RdfDocument, UndeclaredProperties};
use crate::Limits;

/// Reads ontologies in the RDF syntaxes that the codec `T` reads.
///
/// `T` gives the triples of the default graph; the mapping makes axioms of
/// them, as [`RdfDocument`] says. What `T` leaves out, such as the statements
/// of named graphs, is in the opened document and in its summary, and in the
/// message when the document has no usable ontology header.
#[derive(Debug, Clone, Default)]
pub struct RdfFormat<T> {
    codec: T,
    refusals: MappingRefusals,
    undeclared: UndeclaredProperties,
    limits: Limits,
}

impl<T> RdfFormat<T> {
    /// A statement without a meaning in OWL 2 is an error, also one with a
    /// property that nothing declares, and the limits are the default ones.
    #[must_use]
    pub fn new(codec: T) -> Self {
        Self {
            codec,
            refusals: MappingRefusals::default(),
            undeclared: UndeclaredProperties::default(),
            limits: Limits::default(),
        }
    }

    /// What happens to a statement without a meaning in OWL 2.
    #[must_use]
    pub fn with_refusals(self, refusals: MappingRefusals) -> Self {
        Self { refusals, ..self }
    }

    /// What happens to a property that neither the document nor its imports
    /// declare. Give all documents of an imports closure the same choice, so
    /// that each tells how it uses such a property.
    #[must_use]
    pub fn with_undeclared_properties(self, undeclared: UndeclaredProperties) -> Self {
        Self { undeclared, ..self }
    }

    /// How deep and how large one axiom may be. A program that opens several
    /// documents at once gives each its share of the memory.
    #[must_use]
    pub fn with_limits(self, limits: Limits) -> Self {
        Self { limits, ..self }
    }
}

impl<T: TripleFormat> RdfFormat<T> {
    /// The triples of `reader`, each read when it is asked for. The mapping
    /// takes them one by one, so this needs no slot between the two, as
    /// [`Pulled`](owl_structural_model::Pulled) has.
    ///
    /// Boxed once for each document: the future of a codec can be large, and
    /// would otherwise be part of the caller's, on its stack.
    fn pulled<R: TripleReader>(
        reader: &mut R,
    ) -> impl Stream<Item = Result<Triple, FormatError>> + Send {
        Box::pin(stream::try_unfold(reader, async |reader| {
            let triple = reader.next_triple().await?;
            Ok(triple.map(|triple| (triple, reader)))
        }))
    }

    /// The whole document, and what the codec left out of it.
    ///
    /// Its future takes more than 10 KB, so callers box it. A program that
    /// chooses among several formats would otherwise keep copies of it on its
    /// stack for each of them.
    async fn read<S: DocumentBytes + 'static>(
        &self,
        input: &mut FormatInput<'_, S>,
    ) -> Result<(RdfDocument, PassedOver), FormatError> {
        let mut reader = self.codec.triples(input).await?;
        let triples = Self::pulled(&mut reader);
        let document = RdfDocument::read_within(triples, input.location(), self.limits).await;
        let passed_over = reader.passed_over();
        match document {
            Ok(document) => {
                let document = document.with_undeclared_properties(self.undeclared.clone());
                Ok((document, passed_over))
            }
            // The ontology may be in what was left out.
            Err(error) if error.kind() == FormatErrorKind::Header => {
                Err(error.passing_over(passed_over))
            }
            Err(error) => Err(error),
        }
    }
}

impl<T: TripleFormat> OntologyFormat for RdfFormat<T> {
    type Items<S, D>
        = MappedItems
    where
        S: DocumentBytes + 'static,
        D: DeclarationContext + 'static;

    fn reads(&self, syntax: DocumentSyntax) -> bool {
        self.codec.reads(syntax)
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
        let (document, passed_over) = Box::pin(self.read(&mut input)).await?;
        let opened = document.open(&self.refusals, declarations);
        Ok(opened.with_passed_over(passed_over))
    }

    async fn summarize<S: DocumentBytes + 'static>(
        &self,
        mut input: FormatInput<'_, S>,
    ) -> Result<DocumentSummary<DeclarationFacts>, FormatError> {
        let (document, passed_over) = Box::pin(self.read(&mut input)).await?;
        Ok(document.into_summary().with_passed_over(passed_over))
    }

    async fn name<S: DocumentBytes + 'static>(
        &self,
        mut input: FormatInput<'_, S>,
    ) -> Result<Option<OntologyId>, FormatError> {
        let mut reader = self.codec.triples(&mut input).await?;
        RdfDocument::name(Self::pulled(&mut reader)).await
    }

    async fn declared_kinds<S: DocumentBytes + 'static>(
        &self,
        mut input: FormatInput<'_, S>,
        term: &Iri<String>,
    ) -> Result<EntityKinds, FormatError> {
        let mut reader = self.codec.triples(&mut input).await?;
        RdfDocument::declared_kinds(Self::pulled(&mut reader), term).await
    }
}
