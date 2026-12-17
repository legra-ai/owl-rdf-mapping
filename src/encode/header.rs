//! Ontology header mapping: identity triples, then one streamed item at a time.
use std::future::Future;

use iri_rfc3987::Iri;
use owl_structural_model::{Annotation, OntologyId};
use rdf_structural_model::{BlankNodeId, Subject, Term, Triple};

use super::encoder::Encoder;
use super::vocabulary::{OWL, RDF, iri};
use crate::bounded::Budget;
use crate::{CancellationToken, Limits, MappingError, ReadError, TripleSink};

/// The supplied blank node does not match the ontology identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HeaderMapError {
    #[error("anonymous ontology mapping requires a caller-supplied blank node")]
    MissingBlankNode,
    #[error("a named ontology cannot use a blank node as its RDF subject")]
    UnexpectedBlankNode,
}

/// One direct import or ontology annotation from a header item stream.
#[derive(Debug, Clone, PartialEq)]
pub enum HeaderItem {
    /// A direct `owl:imports` target.
    Import(Iri<String>),
    /// An ontology annotation, possibly carrying nested annotations.
    Annotation(Annotation),
}

/// Lazy asynchronous source of header items, pulled one at a time.
///
/// The mapper awaits each item only after the previous item's triples were
/// accepted by the sink. An exhausted source returns `Ok(None)` and is not
/// polled again.
pub trait HeaderItems {
    type Error;
    fn next(&mut self) -> impl Future<Output = Result<Option<HeaderItem>, Self::Error>> + Send;
}

/// Header mapping failure: structure, item source, or destination sink.
#[derive(Debug, thiserror::Error)]
pub enum HeaderError<H, S> {
    #[error(transparent)]
    Mapping(#[from] MappingError),
    #[error("ontology header item source failed")]
    Source(H),
    #[error("RDF sink failed")]
    Sink(S),
}

impl<H, S> HeaderError<H, S> {
    fn from_encoder(error: ReadError<S>) -> Self {
        match error {
            ReadError::Mapping(error) => Self::Mapping(error),
            ReadError::Access(error) => Self::Sink(error),
        }
    }
}

/// The RDF subject and version of one ontology header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OntologyHeader {
    subject: Subject,
    version: Option<Iri<String>>,
}

impl OntologyHeader {
    /// Bind an ontology identity to its RDF subject.
    ///
    /// A named ontology uses its ontology IRI. For an anonymous ontology the
    /// caller provides a fresh scoped blank node distinct from other nodes in
    /// the destination graph.
    pub fn try_new(
        identity: &OntologyId,
        anonymous_subject: Option<BlankNodeId>,
    ) -> Result<Self, HeaderMapError> {
        let subject = match (identity.ontology_iri(), anonymous_subject) {
            (Some(iri), None) => Subject::Iri(iri.clone()),
            (None, Some(blank)) => Subject::BlankNode(blank),
            (None, None) => return Err(HeaderMapError::MissingBlankNode),
            (Some(_), Some(_)) => return Err(HeaderMapError::UnexpectedBlankNode),
        };
        Ok(Self {
            subject,
            version: identity.version_iri().cloned(),
        })
    }

    /// The RDF subject of every header triple.
    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    /// Stream the header into `sink`, following Table 1 of [OWL 2 Mapping to
    /// RDF Graphs, Second Edition].
    ///
    /// Emits `rdf:type owl:Ontology` and the optional `owl:versionIRI`, then
    /// pulls `items` one at a time. Each import yields one `owl:imports`
    /// triple; each annotation yields its annotation triple followed by any
    /// reified nested annotations. Every triple is awaited into the sink before
    /// the next is formed and before the next item is pulled; nothing is
    /// retained between items. Each item is validated and charged against a
    /// fresh `limits` budget, so the header as a whole is unbounded in length
    /// while every item stays bounded.
    ///
    /// `scope` names the blank nodes of reified nested annotations. It MUST be
    /// unique to this invocation relative to the destination graph and must not
    /// produce the anonymous ontology subject. Duplicate annotation items are
    /// emitted again; RDF graph semantics erase the repeated triples. Source,
    /// sink failure or cancellation can leave an emitted prefix; transactionality
    /// belongs to the sink.
    ///
    /// [OWL 2 Mapping to RDF Graphs, Second Edition]: https://www.w3.org/TR/2012/REC-owl2-mapping-to-rdf-20121211/#Mapping_from_the_Structural_Specification_to_RDF_Graphs
    pub async fn emit<H: HeaderItems, S: TripleSink>(
        &self,
        items: &mut H,
        scope: Iri<String>,
        limits: &Limits,
        cancellation: &CancellationToken,
        sink: &mut S,
    ) -> Result<(), HeaderError<H::Error, S::Error>> {
        if scope.as_str().len() > limits.max_term_bytes {
            return Err(MappingError::Limit("term bytes").into());
        }
        let mut emission = HeaderEmission {
            header: self,
            scope,
            next: 0,
            limits,
            cancellation,
            sink,
        };
        emission
            .identity()
            .await
            .map_err(HeaderError::from_encoder)?;
        loop {
            if cancellation.is_cancelled() {
                return Err(MappingError::Cancelled.into());
            }
            let Some(item) = items.next().await.map_err(HeaderError::Source)? else {
                return Ok(());
            };
            emission
                .item(&item)
                .await
                .map_err(HeaderError::from_encoder)?;
        }
    }
}

/// Mutable state of one header emission: only the blank-node counter persists
/// across items.
struct HeaderEmission<'a, S> {
    header: &'a OntologyHeader,
    scope: Iri<String>,
    next: usize,
    limits: &'a Limits,
    cancellation: &'a CancellationToken,
    sink: &'a mut S,
}

impl<S: TripleSink> HeaderEmission<'_, S> {
    fn encoder(&mut self) -> Result<Encoder<'_, S>, MappingError> {
        Ok(Encoder {
            budget: Budget::new(self.limits, self.cancellation)?,
            scope: self.scope.clone(),
            next: self.next,
            sink: self.sink,
        })
    }

    async fn identity(&mut self) -> Result<(), ReadError<S::Error>> {
        let header = self.header;
        let mut encoder = self.encoder()?;
        encoder
            .edge(
                &header.subject,
                RDF,
                "type",
                Term::Iri(iri(OWL, "Ontology")),
            )
            .await?;
        if let Some(version) = &header.version {
            encoder
                .edge(
                    &header.subject,
                    OWL,
                    "versionIRI",
                    Term::Iri(version.clone()),
                )
                .await?;
        }
        Ok(())
    }

    async fn item(&mut self, item: &HeaderItem) -> Result<(), ReadError<S::Error>> {
        let header = self.header;
        match item {
            HeaderItem::Import(target) => {
                let mut encoder = self.encoder()?;
                encoder
                    .push(Triple::new(
                        header.subject.clone(),
                        iri(OWL, "imports"),
                        Term::Iri(target.clone()),
                    ))
                    .await
            }
            HeaderItem::Annotation(annotation) => {
                crate::preflight::validate_annotation(
                    annotation,
                    &self.scope,
                    self.limits,
                    self.cancellation,
                )?;
                let mut encoder = self.encoder()?;
                encoder.annotation(&header.subject, annotation, 1).await?;
                self.next = encoder.next;
                Ok(())
            }
        }
    }
}
