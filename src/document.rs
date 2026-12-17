//! Whole-document reverse mapping: one pass over the graph, one item at a time.
use crate::bounded::Budget;
use crate::decode::Decoder;
use crate::encode::name;
use crate::encode::{OWL, RDF, RDFS, iri, structural_predicate};

const XSD: &str = "http://www.w3.org/2001/XMLSchema#";
use crate::{
    CancellationToken, DeclarationLookup, HeaderItem, Limits, MappingError, Pattern, RdfRead,
    ReadError, TripleCursor,
};
use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, OntologyId};
use rdf_structural_model::{Subject, Term, Triple};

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

/// What a subject node is, judged from its own outgoing triples.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Role {
    /// The subject of `rdf:type owl:Ontology`.
    Ontology,
    /// An `owl:Axiom`/`owl:Annotation` reification descriptor.
    Descriptor,
    /// The blank node of an n-ary axiom form, with its type.
    NaryAxiom(Iri<String>),
    /// A blank class expression, data range, list, or inverse property.
    Structural,
    /// A named resource or an anonymous individual.
    Resource,
}

/// How the document reader treats one triple.
enum Selection {
    OntologyRoot,
    HeaderRoot,
    AxiomRoot,
    Consumed,
}

impl Role {
    const NARY_TYPES: [&'static str; 4] = [
        "AllDisjointClasses",
        "AllDisjointProperties",
        "AllDifferent",
        "NegativePropertyAssertion",
    ];
    const STRUCTURAL_TYPES: [(&'static str, &'static str); 6] = [
        (OWL, "Restriction"),
        (OWL, "Class"),
        (RDFS, "Datatype"),
        (RDF, "List"),
        (OWL, "Axiom"),
        (OWL, "Annotation"),
    ];
    /// Predicates whose triple is an axiom even on a structural subject.
    const AXIOM_PREDICATES: [(&'static str, &'static str); 11] = [
        (RDFS, "subClassOf"),
        (OWL, "equivalentClass"),
        (OWL, "disjointWith"),
        (OWL, "disjointUnionOf"),
        (RDFS, "subPropertyOf"),
        (RDFS, "domain"),
        (RDFS, "range"),
        (OWL, "propertyChainAxiom"),
        (OWL, "hasKey"),
        (OWL, "equivalentProperty"),
        (OWL, "propertyDisjointWith"),
    ];

    /// The constraining facets of the OWL 2 datatype map (Structural
    /// Specification §4): XSD facets and `rdf:langRange`. A blank node
    /// carrying one is a facet descriptor of a datatype restriction.
    fn is_facet(predicate: &Iri<String>) -> bool {
        const FACETS: [&str; 11] = [
            "length",
            "minLength",
            "maxLength",
            "pattern",
            "minInclusive",
            "minExclusive",
            "maxInclusive",
            "maxExclusive",
            "totalDigits",
            "fractionDigits",
            "langRange",
        ];
        let local = predicate.as_str().strip_prefix(XSD).or_else(|| {
            predicate
                .as_str()
                .strip_prefix(RDF)
                .filter(|local| *local == "langRange")
        });
        local.is_some_and(|local| FACETS.contains(&local))
    }

    fn is_axiom_predicate(predicate: &Iri<String>) -> bool {
        Self::AXIOM_PREDICATES
            .iter()
            .any(|(ns, local)| predicate == name(ns, local))
    }

    /// Mapping §3: which triples start an item and which belong to the
    /// structure of another item's root.
    fn select(&self, triple: &Triple) -> Selection {
        let typed = |ns: &str, local: &str| {
            triple.predicate() == name(RDF, "type") && triple.object() == name(ns, local)
        };
        match self {
            Self::Ontology if typed(OWL, "Ontology") => Selection::OntologyRoot,
            Self::Ontology => Selection::HeaderRoot,
            Self::Descriptor => Selection::Consumed,
            Self::NaryAxiom(kind)
                if triple.predicate() == name(RDF, "type")
                    && triple.object() == &Term::Iri(kind.clone()) =>
            {
                Selection::AxiomRoot
            }
            Self::NaryAxiom(_) => Selection::Consumed,
            Self::Structural
                if Self::is_axiom_predicate(triple.predicate())
                    || matches!(triple.object(), Term::Iri(kind)
                        if triple.predicate() == name(RDF, "type")
                            && crate::assertions::characteristic_type(kind).is_some()) =>
            {
                Selection::AxiomRoot
            }
            Self::Structural => Selection::Consumed,
            Self::Resource => Selection::AxiomRoot,
        }
    }
}

/// Facts about a blank node gathered in one streaming pass.
#[derive(Default)]
struct Evidence {
    descriptor: bool,
    nary: Option<Iri<String>>,
    structural: bool,
}

impl Evidence {
    fn observe(&mut self, row: &Triple) {
        let predicate = row.predicate();
        if predicate == name(OWL, "annotatedSource") {
            self.descriptor = true;
        } else if predicate == name(RDF, "type") {
            if let Term::Iri(kind) = row.object() {
                if let Some(local) = kind.as_str().strip_prefix(OWL)
                    && Role::NARY_TYPES.contains(&local)
                {
                    self.nary = Some(kind.clone());
                }
                if Role::STRUCTURAL_TYPES
                    .iter()
                    .any(|(ns, local)| kind == name(ns, local))
                {
                    self.structural = true;
                }
            }
        } else if (structural_predicate(predicate) && !Role::is_axiom_predicate(predicate))
            || Role::is_facet(predicate)
        {
            self.structural = true;
        }
    }

    fn role(self) -> Role {
        if self.descriptor {
            Role::Descriptor
        } else if let Some(kind) = self.nary {
            Role::NaryAxiom(kind)
        } else if self.structural {
            Role::Structural
        } else {
            Role::Resource
        }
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
/// in the scan; none is buffered.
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
        }
    }

    /// The next entry, or `None` after the last triple of the document.
    pub async fn next(&mut self) -> Result<Option<DocumentEntry>, ReadError<R::Error>> {
        loop {
            self.check()?;
            let Some(triple) = self.scanned().await? else {
                return Ok(None);
            };
            let role = self.role(triple.subject()).await?;
            let outcome = match role.select(&triple) {
                Selection::Consumed => continue,
                Selection::OntologyRoot => self.ontology(&triple).await,
                Selection::HeaderRoot => match self.decoder(&triple)?.header_triple().await {
                    Ok(None) => continue,
                    Ok(Some(item)) => Ok(item),
                    Err(error) => Err(error),
                },
                Selection::AxiomRoot => self
                    .decoder(&triple)?
                    .graph_axiom()
                    .await
                    .map(|axiom| DocumentItem::Axiom(Box::new(axiom))),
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
        let ontology_type = Term::Iri(iri(OWL, "Ontology"));
        if matches!(subject, Subject::Iri(_)) {
            let mut cursor = graph
                .query(
                    Pattern {
                        subject: Some(subject.clone()),
                        predicate: Some(iri(RDF, "type")),
                        object: Some(ontology_type),
                    },
                    limits.max_term_bytes,
                )
                .await
                .map_err(ReadError::Access)?;
            let found = cursor.next().await.map_err(ReadError::Access)?;
            return Ok(if found.is_some() {
                Role::Ontology
            } else {
                Role::Resource
            });
        }
        let mut cursor = graph
            .query(
                Pattern {
                    subject: Some(subject.clone()),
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
            if row.predicate() == name(RDF, "type") && row.object() == &ontology_type {
                return Ok(Role::Ontology);
            }
            evidence.observe(&row);
        }
        Ok(evidence.role())
    }
}
