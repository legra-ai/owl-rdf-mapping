//! Whole-document reverse mapping: one pass over the graph, one item at a time.
mod referenced;
mod role;

use crate::bounded::Budget;
use crate::decode::Decoder;
use crate::encode::name;
use crate::encode::{OWL, RDF, iri_ref, term_ref};
use crate::implied::AddedDeclaration;
use crate::redundant::RedundantType;
use referenced::OntologyReference;
use role::{Evidence, Role, Selection};

use crate::{
    CancellationToken, DeclarationLookup, HeaderItem, Limits, MappingError, Pattern, RdfRead,
    ReadError, TripleCursor,
};
use owl_structural_model::{Axiom, OntologyId};
use rdf_structural_model::{Subject, Triple};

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
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentEntry {
    root: Triple,
    outcome: Result<DocumentItem, MappingError>,
}

impl DocumentEntry {
    /// The main triple the item was read from.
    pub fn root(&self) -> &Triple {
        &self.root
    }

    /// The item, or why the root was refused.
    pub fn outcome(&self) -> Result<&DocumentItem, &MappingError> {
        self.outcome.as_ref()
    }

    /// The main triple and its outcome.
    pub fn into_parts(self) -> (Triple, Result<DocumentItem, MappingError>) {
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
/// Memory stays bounded independent of the document size: the reader keeps
/// the scan cursor, the first ontology subject, and the role of the most
/// recent subject. Each item is decoded under a fresh [`Limits`] budget.
/// The mapping genuinely needs lookups over the document graph: typing
/// declarations, a blank node's role (judged by streaming its outgoing
/// triples once, without retaining them), and the structure below each
/// root. Those lookups go through [`RdfRead`] and stay within this single
/// document; declarations made elsewhere come from `declarations`.
///
/// A refused root is reported as an entry carrying its [`MappingError`] and
/// the stream continues. Backend failures and cancellation end the stream.
/// Bounded memory rules out tracking which triples were consumed, so the
/// reader does not report structural triples that no root reaches (§3's
/// "no triples left" condition for OWL 2 DL).
pub struct DocumentReader<'a, R: RdfRead + 'a, D> {
    graph: &'a R,
    declarations: &'a D,
    limits: &'a Limits,
    cancellation: &'a CancellationToken,
    scan: Option<R::Cursor<'a>>,
    ontology: Option<Subject>,
    recent: Option<(Subject, Role)>,
    /// The declaration Table 6 adds beside the previous main triple.
    added: Option<DocumentEntry>,
    /// Whether the missing header was reported at the end of the scan.
    refused_headerless: bool,
}

impl<'a, R: RdfRead + 'a, D: DeclarationLookup<R::Error>> DocumentReader<'a, R, D> {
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
            ontology: None,
            recent: None,
            added: None,
            refused_headerless: false,
        }
    }

    /// The next entry, or `None` after the last triple of the document.
    pub async fn next(&mut self) -> Result<Option<DocumentEntry>, ReadError<R::Error>> {
        if let Some(entry) = self.added.take() {
            return Ok(Some(entry));
        }
        loop {
            self.check()?;
            let Some(triple) = self.scanned().await? else {
                return self.ended();
            };
            let role = self.role(triple.subject()).await?;
            let mut selection = role.select(&triple);
            if matches!(selection, Selection::AxiomRoot)
                && RedundantType::is_redundant(self.graph, self.limits, &triple).await?
            {
                selection = Selection::Consumed;
            }
            let outcome = match selection {
                Selection::Consumed => continue,
                Selection::OntologyRoot => self.ontology(&triple).await,
                Selection::HeaderRoot => match self.decoder(&triple)?.header_triple().await {
                    Ok(None) => continue,
                    Ok(Some(item)) => Ok(item),
                    Err(error) => Err(error),
                },
                Selection::AxiomRoot => {
                    let axiom = self.decoder(&triple)?.graph_axiom().await;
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
    /// header, so a document without one ends with a typed refusal, once.
    fn ended(&mut self) -> Result<Option<DocumentEntry>, ReadError<R::Error>> {
        if self.ontology.is_none() && !self.refused_headerless {
            self.refused_headerless = true;
            return Err(MappingError::MissingOntologyHeader.into());
        }
        Ok(None)
    }

    fn check(&self) -> Result<(), MappingError> {
        if self.cancellation.is_cancelled() {
            return Err(MappingError::Cancelled);
        }
        Ok(())
    }

    async fn scanned(&mut self) -> Result<Option<Triple>, ReadError<R::Error>> {
        if self.scan.is_none() {
            let graph = self.graph;
            let cursor = graph
                .query(Pattern::default(), self.limits.max_term_bytes)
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

    fn decoder<'b>(&'b self, main: &'b Triple) -> Result<Decoder<'b, R, D>, MappingError> {
        Ok(Decoder {
            main,
            reader: self.graph,
            declarations: self.declarations,
            budget: Budget::new(self.limits, self.cancellation)?,
        })
    }

    /// Mapping §3.1.2: a document has exactly one ontology header.
    async fn ontology(&mut self, triple: &Triple) -> Result<DocumentItem, ReadError<R::Error>> {
        match &self.ontology {
            Some(first) if first != triple.subject() => {
                return Err(MappingError::Malformed("document has more than one ontology").into());
            }
            Some(_) => {}
            None => self.ontology = Some(triple.subject().clone()),
        }
        self.decoder(triple)?
            .ontology_id()
            .await
            .map(DocumentItem::Ontology)
    }

    async fn role(&mut self, subject: &Subject) -> Result<Role, ReadError<R::Error>> {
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
    ) -> Result<Role, ReadError<R::Error>> {
        if matches!(subject, Subject::Iri(_)) {
            let mut cursor = graph
                .query(
                    Pattern {
                        subject: Some(subject),
                        predicate: Some(iri_ref(RDF, "type")),
                        object: Some(term_ref(OWL, "Ontology")),
                    },
                    limits.max_term_bytes,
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
                limits.max_term_bytes,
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
    ) -> Result<Role, ReadError<R::Error>> {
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
