//! Checked OWL axiom and nested annotation reification.
use crate::decode::{Decoder, one};
use crate::encode::{OWL, RDF, iri, structural_predicate, term};
use crate::{MappingError, Pattern, RdfRead};
use owl_structural_model::{Annotation, AnnotationValue, AxiomAnnotations};
use rdf_structural_model::{Subject, Term, Triple};
impl<R: RdfRead> Decoder<'_, R> {
    pub(crate) fn annotations<'a>(
        &'a mut self,
        base: &'a Triple,
        kind: &'static str,
        depth: usize,
        path: &'a mut Vec<Subject>,
    ) -> crate::bounded::ReadFuture<'a, AxiomAnnotations, R::Error> {
        Box::pin(async move {
            self.budget.check(depth)?;
            let candidates = self
                .rows(Pattern {
                    subject: None,
                    predicate: Some(iri(OWL, "annotatedSource")),
                    object: Some(term(base.subject())),
                })
                .await?;
            let mut matched = None;
            for candidate in candidates {
                self.budget.check(depth)?;
                let rows = self.outgoing(candidate.subject()).await?;
                one(&rows, OWL, "annotatedSource")?;
                let property = one(&rows, OWL, "annotatedProperty")?;
                let target = one(&rows, OWL, "annotatedTarget")?;
                if !matches!(property, Term::Iri(_)) {
                    return Err(MappingError::Malformed("annotatedProperty must be IRI").into());
                }
                if property == &Term::Iri(base.predicate().clone()) && target == base.object() {
                    if !matches!(candidate.subject(), Subject::BlankNode(_)) {
                        return Err(
                            MappingError::Malformed("annotation descriptor must be blank").into(),
                        );
                    }
                    if one(&rows, RDF, "type")? != &Term::Iri(iri(OWL, kind)) {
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
                if [
                    iri(RDF, "type"),
                    iri(OWL, "annotatedSource"),
                    iri(OWL, "annotatedProperty"),
                    iri(OWL, "annotatedTarget"),
                ]
                .contains(row.predicate())
                {
                    continue;
                }
                if structural_predicate(row.predicate()) {
                    return Err(MappingError::Unsupported(
                        "structural predicate on annotation descriptor",
                    )
                    .into());
                }
                self.budget.node(depth)?;
                let value = match row.object() {
                    Term::Iri(v) => AnnotationValue::Iri(v.clone()),
                    Term::Literal(v) => {
                        crate::preflight::check_literal(v)?;
                        AnnotationValue::Literal(v.clone())
                    }
                    Term::BlankNode(v) => AnnotationValue::AnonymousIndividual(v.clone()),
                    _ => return Err(MappingError::Unsupported("annotation value").into()),
                };
                let nested = self
                    .annotations(&row, "Annotation", depth + 1, path)
                    .await?;
                annotations
                    .push(Annotation::new(row.predicate().clone(), value).with_annotations(nested));
            }
            path.pop();
            if annotations.is_empty() {
                return Err(MappingError::Malformed("empty annotation descriptor").into());
            }
            Ok(AxiomAnnotations::new(annotations))
        })
    }
}
