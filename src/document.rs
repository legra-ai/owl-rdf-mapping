//! Whole-document reverse mapping: one pass over the graph, one item at a time.
mod descriptor;
mod headers;
mod leftovers;
mod referenced;
mod role;

use crate::budget::Budget;
use crate::decode::Decoder;
use crate::encode::name;
use crate::encode::{OWL, RDF, iri_ref, term_ref};
use crate::implied::AddedDeclaration;
use crate::redundant::RedundantType;
use headers::Headers;
pub use headers::OntologyNode;
use leftovers::Leftovers;
use referenced::OntologyReference;
use role::{Evidence, Role, Selection};

use crate::consumption::Attested;
use crate::{
    CancellationToken, ConsumptionRead, DeclarationLookup, HeaderItem, Limits, MappingError,
    Pattern, ReadError, Row, TripleCursor,
};
use owl_structural_model::{Axiom, OntologyId};
use rdf_structural_model::Subject;

/// One structural item of an ontology document.
#[derive(Debug, Clone, PartialEq)]
pub enum DocumentItem {
    /// The ontology ID of the document's header.
    Ontology(OntologyId),
    /// A direct import or an ontology annotation of the header.
    Header(HeaderItem),
    /// An axiom, boxed: axioms are far larger than the header items.
    Axiom(Box<Axiom>),
}

/// The outcome of one main triple: an item, or the typed refusal of that
/// root. A refusal does not end the document.
///
/// The root is the row the reader served, lending the graph's terms for
/// `'a`; [`Row::to_triple`] owns it.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentEntry<'a> {
    root: Row<'a>,
    outcome: Result<DocumentItem, MappingError>,
}

impl<'a> DocumentEntry<'a> {
    /// The main triple the item was read from.
    pub fn root(&self) -> &Row<'a> {
        &self.root
    }

    /// The item, or why the root was refused.
    pub fn outcome(&self) -> Result<&DocumentItem, &MappingError> {
        self.outcome.as_ref()
    }

    /// The main triple and its outcome.
    pub fn into_parts(self) -> (Row<'a>, Result<DocumentItem, MappingError>) {
        (self.root, self.outcome)
    }
}

/// Reverse-map a whole ontology document graph (Mapping §3) as a pull-based
/// asynchronous stream of [`DocumentEntry`] values.
///
/// The reader makes one lazy pass over the document's triples and selects
/// main triples itself: the ontology header (§3.1.2) yields the ontology ID,
/// each import and each ontology annotation; every other main triple yields
/// one axiom through the same bounded decoder as [`crate::read_axiom`].
/// Triples of blank class expressions, data ranges, lists, inverse property
/// expressions and reification descriptors are consumed by their root and
/// not reported separately. Items arrive in the order of their main triples
/// in the scan; none is buffered, except the one declaration Mapping
/// Table 6 adds beside an OWL 1 DL characteristic type, which follows the
/// item of that type.
///
/// The reader itself keeps a bounded state whatever the document size:
/// the scan cursor, at most two ontology header nodes, and the role of the most
/// recent subject. Each item is decoded under a fresh [`Limits`] budget.
/// The mapping genuinely needs lookups over the document graph: typing
/// declarations, a blank node's role (judged by streaming its outgoing
/// triples once, without retaining them), and the structure below each
/// root. Those lookups go through [`crate::RdfRead`] and stay within this single
/// document; declarations made elsewhere come from `declarations`. What
/// the graph keeps to know which triples were consumed is the graph's:
/// see [`ConsumptionRead`] and its implementations.
///
/// A refused root is reported as an entry carrying its [`MappingError`] and
/// the stream continues. Backend failures and cancellation end the stream.
/// Every triple an item maps, the item's main triple and the rows its
/// decode read, is marked consumed in the graph
/// ([`ConsumptionRead::end_consumption`]); a refused item's triples are
/// marked too, as its refusal reports them. The rows of a reification
/// descriptor are marked only by the item of the triple it annotates.
/// After the scan, each triple left unmarked is reported as an entry
/// refused with [`MappingError::Unconsumed`], or with
/// [`MappingError::AnnotatedTripleAbsent`] when it belongs to a descriptor
/// of a triple the graph does not hold: Mapping §3 admits a graph as
/// OWL 2 DL only when no triple is left over. A document with no ontology
/// header, or with more than one, then ends in a typed refusal
/// ([`MappingError::MissingOntologyHeader`],
/// [`MappingError::MultipleOntologyHeaders`]). Nothing is dropped without a report,
/// unless the caller gave that up by name with
/// [`crate::WithoutLeftoverDetection`]; [`Self::coverage`] says which.
pub struct DocumentReader<'a, R: ConsumptionRead + 'a, D> {
    graph: &'a R,
    declarations: &'a D,
    limits: &'a Limits,
    cancellation: &'a CancellationToken,
    scan: Option<R::Cursor<'a>>,
    /// The header nodes met so far, two at the most.
    headers: Headers,
    recent: Option<(Subject, Role)>,
    /// Whether the latest left-over subject annotates an absent triple.
    judged: Option<(Subject, bool)>,
    /// The declaration Table 6 adds beside the previous main triple.
    added: Option<DocumentEntry<'a>>,
    /// Whether the document was refused at the end of the scan, for
    /// having no ontology header or more than one.
    refused: bool,
    /// The final pass over the triples no item consumed.
    leftovers: Leftovers<R::Cursor<'a>>,
    /// Whether the stream ended: `next` returned `None`.
    ended: bool,
}

impl<'a, R: ConsumptionRead + 'a, D: DeclarationLookup> DocumentReader<'a, R, D> {
    /// A reader over one document graph; nothing is read until [`Self::next`].
    pub fn new(
        graph: &'a R,
        declarations: &'a D,
        limits: &'a Limits,
        cancellation: &'a CancellationToken,
    ) -> Self {
        Self {
            graph,
            declarations,
            limits,
            cancellation,
            scan: None,
            headers: Headers::default(),
            recent: None,
            judged: None,
            added: None,
            refused: false,
            leftovers: Leftovers::Pending,
            ended: false,
        }
    }

    /// What this read proves about left-over triples, once the stream has
    /// ended (`next` returned `None`); `None` before that, and after a
    /// stream that ended in an error.
    ///
    /// [`crate::Complete`] says every triple was mapped or reported as a
    /// refused entry. [`crate::LeftoversUnchecked`] says left-over triples
    /// were not looked for. The type follows from the graph, so a caller
    /// that needs a complete mapping asks for `Complete` in its signature.
    #[must_use]
    pub fn coverage(&self) -> Option<R::Coverage> {
        self.ended.then(R::Coverage::attest)
    }

    /// The next entry, or `None` after the last triple of the document.
    ///
    /// The future is `Send`, so a reader runs inside `tokio::spawn`.
    #[allow(
        clippy::should_implement_trait,
        reason = "an async pull: `Iterator::next` cannot await"
    )]
    pub fn next(
        &mut self,
    ) -> impl Future<Output = Result<Option<DocumentEntry<'a>>, ReadError<R::Error, D::Error>>> + Send + '_
    {
        self.advance()
    }

    async fn advance(
        &mut self,
    ) -> Result<Option<DocumentEntry<'a>>, ReadError<R::Error, D::Error>> {
        if let Some(entry) = self.added.take() {
            return Ok(Some(entry));
        }
        loop {
            self.check()?;
            let Some(triple) = self.scanned().await? else {
                return self.ended().await;
            };
            // Classifying the subject may scan again; keep this row's mark.
            self.graph.hold_scanned();
            let role = self.role(triple.subject()).await?;
            let selection = role.select(&triple);
            let redundant = matches!(selection, Selection::AxiomRoot)
                && RedundantType::is_redundant(self.graph, self.limits, &triple).await?;
            // Consumed by the type it accompanies (Mapping Table 6), or
            // removed with the header (Table 5).
            if redundant || matches!(selection, Selection::Dropped) {
                self.graph
                    .consume_scanned()
                    .await
                    .map_err(ReadError::Access)?;
                continue;
            }
            if matches!(selection, Selection::Consumed) {
                continue;
            }
            self.graph.begin_consumption();
            let outcome = match selection {
                Selection::Consumed | Selection::Dropped => unreachable!("skipped above"),
                Selection::OntologyRoot => self.ontology(&triple).await,
                Selection::HeaderRoot => match self.decoder(&triple)?.header_triple().await {
                    Ok(None) => {
                        self.consume(true).await?;
                        continue;
                    }
                    Ok(Some(item)) => Ok(item),
                    Err(error) => Err(error),
                },
                Selection::AxiomRoot => {
                    let axiom = self.decoder(&triple)?.graph_axiom().await;
                    self.consume(!matches!(axiom, Err(ReadError::Access(_))))
                        .await?;
                    if axiom.is_ok()
                        && let Some(added) =
                            AddedDeclaration::of(self.graph, self.limits, &triple).await?
                    {
                        self.added = Some(DocumentEntry {
                            root: triple.clone(),
                            outcome: Ok(DocumentItem::Axiom(Box::new(added))),
                        });
                    }
                    axiom.map(|axiom| DocumentItem::Axiom(Box::new(axiom)))
                }
            };
            if !matches!(selection, Selection::AxiomRoot) {
                self.consume(!matches!(outcome, Err(ReadError::Access(_))))
                    .await?;
            }
            return match outcome {
                Ok(item) => Ok(Some(DocumentEntry {
                    root: triple,
                    outcome: Ok(item),
                })),
                Err(ReadError::Mapping(MappingError::Cancelled)) => {
                    Err(MappingError::Cancelled.into())
                }
                Err(ReadError::Mapping(error)) => Ok(Some(DocumentEntry {
                    root: triple,
                    outcome: Err(error),
                })),
                Err(access) => Err(access),
            };
        }
    }

    /// The end of the scan: Mapping §3.1.2 requires exactly one ontology
    /// header ("It MUST be possible to match exactly one such pattern to G
    /// in exactly one way"), so a document without one, or with more than
    /// one, ends with a typed refusal, once.
    async fn ended(&mut self) -> Result<Option<DocumentEntry<'a>>, ReadError<R::Error, D::Error>> {
        if let Some(leftover) = self.leftover().await? {
            let refusal = self.leftover_refusal(&leftover).await?;
            return Ok(Some(DocumentEntry {
                root: leftover,
                outcome: Err(refusal),
            }));
        }
        if !self.refused
            && let Some(refusal) = self.headers.refusal()
        {
            self.refused = true;
            return Err(refusal.into());
        }
        self.ended = !self.refused;
        Ok(None)
    }

    fn check(&self) -> Result<(), MappingError> {
        if self.cancellation.is_cancelled() {
            return Err(MappingError::Cancelled);
        }
        Ok(())
    }

    async fn scanned(&mut self) -> Result<Option<Row<'a>>, ReadError<R::Error, D::Error>> {
        if self.scan.is_none() {
            let graph = self.graph;
            let cursor = graph
                .scan(self.limits.axiom_bytes.get())
                .await
                .map_err(ReadError::Access)?;
            self.scan = Some(cursor);
        }
        let Some(scan) = self.scan.as_mut() else {
            return Ok(None);
        };
        let next = scan.next().await.map_err(ReadError::Access)?;
        self.check()?;
        Ok(next)
    }

    fn decoder<'b>(&'b self, main: &'b Row<'b>) -> Result<Decoder<'b, R, D>, MappingError> {
        Ok(Decoder {
            main,
            reader: self.graph,
            declarations: self.declarations,
            budget: Budget::new(self.limits, self.cancellation)?,
            recording: Some(self.graph),
        })
    }

    /// The ontology ID of one header. Mapping §3.1.2 allows a document
    /// exactly one header, but which of several a scan meets first is the
    /// store's choice, so every header is read alike and the document is
    /// refused as a whole when the scan has ended ([`Self::ended`]).
    async fn ontology(
        &mut self,
        triple: &Row<'_>,
    ) -> Result<DocumentItem, ReadError<R::Error, D::Error>> {
        self.headers.observe(triple.subject());
        self.decoder(triple)?
            .ontology_id()
            .await
            .map(DocumentItem::Ontology)
    }

    async fn role(&mut self, subject: &Subject) -> Result<Role, ReadError<R::Error, D::Error>> {
        if let Some((recent, role)) = &self.recent
            && recent == subject
        {
            return Ok(role.clone());
        }
        let role = Self::classify(self.graph, self.limits, self.cancellation, subject).await?;
        self.recent = Some((subject.clone(), role.clone()));
        Ok(role)
    }

    /// Judge a subject by streaming its outgoing triples once, retaining none.
    ///
    /// An associated function over the borrowed context, so its future never
    /// holds the reader (whose scan cursor need not be `Sync`).
    async fn classify(
        graph: &R,
        limits: &Limits,
        cancellation: &CancellationToken,
        subject: &Subject,
    ) -> Result<Role, ReadError<R::Error, D::Error>> {
        if matches!(subject, Subject::Iri(_)) {
            let mut cursor = graph
                .query(
                    Pattern {
                        subject: Some(subject),
                        predicate: Some(iri_ref(RDF, "type")),
                        object: Some(term_ref(OWL, "Ontology")),
                    },
                    limits.axiom_bytes.get(),
                )
                .await
                .map_err(ReadError::Access)?;
            let found = cursor.next().await.map_err(ReadError::Access)?;
            return if found.is_some() {
                Self::ontology_role(graph, limits, cancellation, subject).await
            } else {
                Ok(Role::Resource)
            };
        }
        let mut cursor = graph
            .query(
                Pattern {
                    subject: Some(subject),
                    ..Pattern::default()
                },
                limits.axiom_bytes.get(),
            )
            .await
            .map_err(ReadError::Access)?;
        let mut evidence = Evidence::default();
        while let Some(row) = cursor.next().await.map_err(ReadError::Access)? {
            if cancellation.is_cancelled() {
                return Err(MappingError::Cancelled.into());
            }
            if row.predicate() == name(RDF, "type") && row.object() == term_ref(OWL, "Ontology") {
                drop(cursor);
                return Self::ontology_role(graph, limits, cancellation, subject).await;
            }
            evidence.observe(&row);
        }
        Ok(evidence.role())
    }

    /// Mapping §3.1.2 Table 4: a subject typed `owl:Ontology` is a header
    /// unless another ontology names it through an ontology property.
    async fn ontology_role(
        graph: &R,
        limits: &Limits,
        cancellation: &CancellationToken,
        subject: &Subject,
    ) -> Result<Role, ReadError<R::Error, D::Error>> {
        Ok(
            if OntologyReference::new(graph, limits, cancellation)
                .is_referenced(subject)
                .await?
            {
                Role::ReferencedOntology
            } else {
                Role::Ontology
            },
        )
    }
}
