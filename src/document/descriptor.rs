//! Why a left-over triple was left over, where the mapping can say.
use iri_rfc3987::Iri;
use rdf_structural_model::{Subject, Term};

use super::DocumentReader;
use crate::encode::{OWL, name};
use crate::{
    CancellationToken, ConsumptionRead, DeclarationLookup, Limits, MappingError, Pattern,
    ReadError, Row, TripleCursor,
};

/// The triple a reification descriptor annotates, gathered from the
/// descriptor's own rows in one streaming pass.
#[derive(Default)]
struct Annotated {
    source: Field,
    property: Field,
    target: Field,
}

/// The value of one `owl:annotated*` predicate of a descriptor.
#[derive(Default)]
enum Field {
    #[default]
    Absent,
    One(Term),
    /// Two distinct values: the descriptor names no single triple.
    Several,
}

impl Field {
    fn observe(&mut self, value: &Term) {
        *self = match std::mem::take(self) {
            Self::Absent => Self::One(value.clone()),
            Self::One(seen) if &seen == value => Self::One(seen),
            Self::One(_) | Self::Several => Self::Several,
        };
    }
}

impl Annotated {
    fn observe(&mut self, row: &Row<'_>) {
        let predicate = row.predicate();
        if predicate == name(OWL, "annotatedSource") {
            self.source.observe(row.object());
        } else if predicate == name(OWL, "annotatedProperty") {
            self.property.observe(row.object());
        } else if predicate == name(OWL, "annotatedTarget") {
            self.target.observe(row.object());
        }
    }

    /// The annotated triple, when the descriptor names exactly one that an
    /// RDF graph can hold.
    fn triple(self) -> Option<(Subject, Iri<String>, Term)> {
        let (Field::One(source), Field::One(Term::Iri(property)), Field::One(target)) =
            (self.source, self.property, self.target)
        else {
            return None;
        };
        let source = match source {
            Term::Iri(iri) => Subject::Iri(iri),
            Term::BlankNode(node) => Subject::BlankNode(node),
            _ => return None,
        };
        Some((source, property, target))
    }
}

impl<'a, R: ConsumptionRead + 'a, D: DeclarationLookup> DocumentReader<'a, R, D> {
    /// The refusal of the left-over `triple`.
    ///
    /// A triple of a reification descriptor whose annotated triple is not
    /// in the graph is refused as [`MappingError::AnnotatedTripleAbsent`]:
    /// Mapping §3.2.2 Table 10 and §3.2.5 Table 17 match a descriptor only
    /// together with the triple it annotates. Any other left-over triple
    /// is [`MappingError::Unconsumed`]. The verdict of the latest subject
    /// is kept, so a subject's rows served in a run cost two queries.
    pub(super) async fn leftover_refusal(
        &mut self,
        triple: &Row<'_>,
    ) -> Result<MappingError, ReadError<R::Error, D::Error>> {
        let absent = match &self.judged {
            Some((subject, absent)) if subject == triple.subject() => *absent,
            _ => {
                let absent = Self::annotates_absent_triple(
                    self.graph,
                    self.limits,
                    self.cancellation,
                    triple.subject(),
                )
                .await?;
                self.judged = Some((triple.subject().clone(), absent));
                absent
            }
        };
        Ok(if absent {
            MappingError::AnnotatedTripleAbsent
        } else {
            MappingError::Unconsumed
        })
    }

    /// Whether `subject` is a descriptor of a triple the graph lacks.
    ///
    /// An associated function over the borrowed context, so its future
    /// never holds the reader (whose cursors need not be `Sync`).
    async fn annotates_absent_triple(
        graph: &R,
        limits: &Limits,
        cancellation: &CancellationToken,
        subject: &Subject,
    ) -> Result<bool, ReadError<R::Error, D::Error>> {
        let mut annotated = Annotated::default();
        {
            let mut rows = graph
                .query(
                    Pattern {
                        subject: Some(subject),
                        ..Pattern::default()
                    },
                    limits.axiom_bytes.get(),
                )
                .await
                .map_err(ReadError::Access)?;
            while let Some(row) = rows.next().await.map_err(ReadError::Access)? {
                if cancellation.is_cancelled() {
                    return Err(MappingError::Cancelled.into());
                }
                annotated.observe(&row);
            }
        }
        let Some((source, property, target)) = annotated.triple() else {
            return Ok(false);
        };
        let mut found = graph
            .query(
                Pattern {
                    subject: Some(&source),
                    predicate: Some(&property),
                    object: Some(&target),
                },
                limits.axiom_bytes.get(),
            )
            .await
            .map_err(ReadError::Access)?;
        Ok(found.next().await.map_err(ReadError::Access)?.is_none())
    }
}
