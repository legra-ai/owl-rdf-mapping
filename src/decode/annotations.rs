//! Checked OWL axiom and nested annotation reification.
use super::{Decoder, one};
use crate::DeclarationLookup;
use crate::Row;
use crate::consumption::Recording;
use crate::encode::{Name, name};
use crate::encode::{OWL, RDF, structural_predicate, term};
use crate::{MappingError, RdfRead, ReadError};
use owl_structural_model::{Annotation, AxiomAnnotations};
use rdf_structural_model::{Subject, Term};
impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    pub(crate) fn annotations<'a>(
        &'a mut self,
        base: &'a Row<'_>,
        kind: &'static str,
        depth: usize,
        path: &'a mut Vec<Subject>,
    ) -> crate::bounded::ReadFuture<'a, AxiomAnnotations, R::Error, D::Error> {
        Box::pin(async move {
            self.budget.check(depth)?;
            // Descriptor candidates stream: only the matching descriptor's edges
            // are retained, never every descriptor sharing this source.
            let source = term(base.subject());
            let mut candidates = self.annotations_of(&source, base.object()).await?;
            let mut matched = None;
            loop {
                let spent = self.budget.spent();
                let Some(candidate) = candidates.next(&mut self.budget).await? else {
                    break;
                };
                self.budget.check(depth)?;
                // RDF is a set: a repeated row names the descriptor already matched.
                if matched
                    .as_ref()
                    .is_some_and(|(node, _)| node == candidate.subject())
                {
                    continue;
                }
                // A candidate annotates some triple of this source, not
                // necessarily this one. Its rows are read to find out, and
                // given back when it annotates another: they are consumed
                // by the item of the triple it annotates, and left over
                // when the graph holds no such triple.
                let before = self.recording.map_or(0, Recording::recorded);
                let rows = self.outgoing(candidate.subject()).await?;
                one(&rows, OWL, "annotatedSource")?;
                let property = one(&rows, OWL, "annotatedProperty")?;
                let target = one(&rows, OWL, "annotatedTarget")?;
                if !matches!(property, Term::Iri(_)) {
                    return Err(MappingError::Malformed("annotatedProperty must be IRI").into());
                }
                if matches!(property, Term::Iri(p) if p == base.predicate())
                    && target == base.object()
                {
                    if !matches!(candidate.subject(), Subject::BlankNode(_)) {
                        return Err(
                            MappingError::Malformed("annotation descriptor must be blank").into(),
                        );
                    }
                    if one(&rows, RDF, "type")? != name(OWL, kind) {
                        return Err(
                            MappingError::Malformed("wrong annotation descriptor type").into()
                        );
                    }

                    if matched.is_some() {
                        return Err(MappingError::Malformed(
                            "multiple matching annotation descriptors",
                        )
                        .into());
                    }
                    matched = Some((candidate.subject().clone(), rows));
                } else {
                    // Its rows are dropped, so they are no cost of this axiom.
                    self.budget.give_back_to(spent);
                    if let Some(recording) = self.recording {
                        recording.forget_from(before);
                    }
                }
            }
            let Some((node, rows)) = matched else {
                return Ok(AxiomAnnotations::empty());
            };
            self.budget.node(depth)?;
            if path.contains(&node) {
                return Err(MappingError::Cycle.into());
            }
            path.push(node);
            // bounded: annotation rows and recursive expansions consume triple/node/depth budgets.
            let mut annotations = Vec::new();
            for row in rows {
                self.budget.check(depth)?;
                if Name::any(
                    &[
                        name(RDF, "type"),
                        name(OWL, "annotatedSource"),
                        name(OWL, "annotatedProperty"),
                        name(OWL, "annotatedTarget"),
                    ],
                    row.predicate(),
                ) {
                    continue;
                }
                annotations.push(self.attached_annotation(&row, depth, path).await?);
            }
            path.pop();
            if annotations.is_empty() {
                return Err(MappingError::Malformed("empty annotation descriptor").into());
            }
            Ok(AxiomAnnotations::new(annotations))
        })
    }
    pub(crate) async fn attached_annotation(
        &mut self,
        row: &Row<'_>,
        depth: usize,
        path: &mut Vec<Subject>,
    ) -> Result<Annotation, ReadError<R::Error, D::Error>> {
        if structural_predicate(row.predicate()) {
            return Err(
                MappingError::Unsupported("structural predicate on annotation descriptor").into(),
            );
        }
        self.budget.node(depth)?;
        let value = crate::assertions::annotation_value(row.object())?;
        let nested = self.annotations(row, "Annotation", depth + 1, path).await?;
        Ok(Annotation::new(row.predicate().clone(), value).with_annotations(nested))
    }
}
