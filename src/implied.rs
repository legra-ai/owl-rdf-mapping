//! Mapping §3.1.2 Table 6: the declaration an OWL 1 DL characteristic type
//! adds to the graph beside itself.
use crate::Row;
use crate::encode::{OWL, RDF, iri, iri_ref, name};
use crate::reserved::ImpliedDeclaration;
use crate::{Limits, Pattern, RdfRead, ReadError, TripleCursor};
use owl_structural_model::{Axiom, Entity, EntityKind};
use rdf_structural_model::{Subject, Term};

/// The `x rdf:type owl:ObjectProperty` triple Table 6 adds for the main
/// triple `x rdf:type T`, as the declaration it yields.
pub(crate) struct AddedDeclaration;

impl AddedDeclaration {
    /// The declaration `triple` adds, unless the graph already has it:
    /// `x` is explicitly declared, or an earlier implying type of `x`
    /// stands for it. Probes only; nothing is retained.
    pub(crate) async fn of<R: RdfRead, L>(
        graph: &R,
        limits: &Limits,
        triple: &Row<'_>,
    ) -> Result<Option<Axiom>, ReadError<R::Error, L>> {
        let (Subject::Iri(entity), Term::Iri(class)) = (triple.subject(), triple.object()) else {
            return Ok(None);
        };
        if triple.predicate() != name(RDF, "type")
            || ImpliedDeclaration::replaces_triple(class)
            || ImpliedDeclaration::kind(class) != Some(EntityKind::ObjectProperty)
        {
            return Ok(None);
        }
        let present = std::iter::once(iri(OWL, "ObjectProperty")).chain(
            ImpliedDeclaration::earlier_types(class, EntityKind::ObjectProperty),
        );
        for other in present {
            let other = Term::Iri(other);
            let pattern = Pattern {
                subject: Some(triple.subject()),
                predicate: Some(iri_ref(RDF, "type")),
                object: Some(&other),
            };
            let mut cursor = graph
                .query(pattern, limits.axiom_bytes.get())
                .await
                .map_err(ReadError::Access)?;
            if cursor.next().await.map_err(ReadError::Access)?.is_some() {
                return Ok(None);
            }
        }
        Ok(Some(Axiom::declaration(Entity::new(
            EntityKind::ObjectProperty,
            entity.clone(),
        ))))
    }
}
