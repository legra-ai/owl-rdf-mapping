//! Mapping §3.1.2 Table 4 side condition: an ontology named by another
//! ontology through an ontology property is not an ontology header.
use crate::encode::{OWL, RDF, iri_ref, term_ref};
use crate::{CancellationToken, Limits, MappingError, Pattern, RdfRead, ReadError, TripleCursor};
use iri_rfc3987::Iri;
use rdf_structural_model::{Subject, Term};

/// One `x rdf:type owl:Ontology` subject, judged against Table 4's side
/// condition `u w x . u rdf:type owl:Ontology . w rdf:type
/// owl:OntologyProperty`.
pub(super) struct OntologyReference<'a, R> {
    graph: &'a R,
    limits: &'a Limits,
    cancellation: &'a CancellationToken,
}

impl<'a, R: RdfRead> OntologyReference<'a, R> {
    /// The ontology properties of the OWL vocabulary itself. The OWL 2
    /// RDF-Based Semantics (§4.2, Table 4.5) types each of them
    /// `owl:OntologyProperty`; like the built-in entities, they are typed
    /// whether or not the document repeats it.
    const BUILTIN: [&'static str; 4] = [
        "imports",
        "priorVersion",
        "backwardCompatibleWith",
        "incompatibleWith",
    ];

    pub(super) const fn new(
        graph: &'a R,
        limits: &'a Limits,
        cancellation: &'a CancellationToken,
    ) -> Self {
        Self {
            graph,
            limits,
            cancellation,
        }
    }

    /// Whether another ontology names `ontology` through an ontology
    /// property. Streams a second scan of the graph, retaining nothing but
    /// the subject last judged. A backend that scans its ontology groups
    /// first ([`RdfRead::scans_ontologies_first`]) is read only up to the
    /// first subject that is not an ontology, where every `u w x` with an
    /// ontology `u` has already passed.
    pub(super) async fn is_referenced<L>(
        &self,
        ontology: &Subject,
    ) -> Result<bool, ReadError<R::Error, L>> {
        let object = match ontology {
            Subject::Iri(iri) => Term::Iri(iri.clone()),
            Subject::BlankNode(blank) => Term::BlankNode(blank.clone()),
            Subject::Extension(_) => return Ok(false),
        };
        let prefix_only = self.graph.scans_ontologies_first();
        let mut scan = self
            .graph
            .query(Pattern::default(), self.limits.axiom_bytes.get())
            .await
            .map_err(ReadError::Access)?;
        // bounded: the subject last judged and whether it is an ontology.
        let mut judged: Option<(Subject, bool)> = None;
        while let Some(row) = scan.next().await.map_err(ReadError::Access)? {
            if self.cancellation.is_cancelled() {
                return Err(MappingError::Cancelled.into());
            }
            let fresh = judged
                .as_ref()
                .is_none_or(|(subject, _)| subject != row.subject());
            if fresh {
                let typed = self
                    .is_typed(row.subject(), term_ref(OWL, "Ontology"))
                    .await?;
                judged = Some((row.subject().clone(), typed));
            }
            let source_is_ontology = judged.as_ref().is_some_and(|(_, typed)| *typed);
            if !source_is_ontology && prefix_only {
                return Ok(false);
            }
            if source_is_ontology
                && row.subject() != ontology
                && row.object() == &object
                && self.is_ontology_property(row.predicate()).await?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn is_ontology_property<L>(
        &self,
        property: &Iri<String>,
    ) -> Result<bool, ReadError<R::Error, L>> {
        if property
            .as_str()
            .strip_prefix(OWL)
            .is_some_and(|local| Self::BUILTIN.contains(&local))
        {
            return Ok(true);
        }
        self.is_typed(
            &Subject::Iri(property.clone()),
            term_ref(OWL, "OntologyProperty"),
        )
        .await
    }

    async fn is_typed<L>(
        &self,
        subject: &Subject,
        class: &Term,
    ) -> Result<bool, ReadError<R::Error, L>> {
        let mut cursor = self
            .graph
            .query(
                Pattern {
                    subject: Some(subject),
                    predicate: Some(iri_ref(RDF, "type")),
                    object: Some(class),
                },
                self.limits.axiom_bytes.get(),
            )
            .await
            .map_err(ReadError::Access)?;
        Ok(cursor.next().await.map_err(ReadError::Access)?.is_some())
    }
}
