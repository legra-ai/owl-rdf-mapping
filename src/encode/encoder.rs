//! Streaming encoder state: every triple goes to the sink as soon as it is formed.
use hashbrown::HashSet;
use iri_rfc3987::Iri;
use owl_structural_model::{Annotation, ClassExpression, Individual, ObjectPropertyExpression};
use rdf_structural_model::{BlankNodeId, Literal, Subject, Term, Triple};

use super::terms::{OWL, RDF, iri};
use super::vocabulary::{annotation_term, structural_predicate, term};
use crate::budget::Budget;
use crate::{MappingError, ReadError, Row, TripleSink};

/// Forward mapping of one axiom. Nothing is retained: each triple is charged to
/// the budget and awaited into the sink before the encoder continues.
pub(super) struct Encoder<'a, S> {
    pub(super) budget: Budget<'a>,
    pub(super) scope: Iri<String>,
    pub(super) next: usize,
    pub(super) sink: &'a mut S,
}

/// The annotations of one node that are written already: RDF is a set.
#[derive(Default)]
struct Siblings<'e> {
    /// Nothing for a single annotation.
    // bounded: one entry for each annotation, charged before.
    seen: Option<HashSet<&'e Annotation>>,
}

impl<'e> Siblings<'e> {
    fn of(annotations: &[Annotation]) -> Self {
        Self {
            seen: (annotations.len() > 1).then(HashSet::new),
        }
    }

    fn is_first(&mut self, annotation: &'e Annotation) -> bool {
        self.seen
            .as_mut()
            .is_none_or(|seen| seen.insert(annotation))
    }
}

impl<S: TripleSink> Encoder<'_, S> {
    pub(super) fn blank(&mut self, depth: usize) -> Result<Subject, ReadError<S::Error>> {
        self.budget.blank(depth)?;
        let label = format!("m{}", self.next);
        self.next += 1;
        Ok(Subject::BlankNode(
            BlankNodeId::try_new(self.scope.clone(), label).expect("generated blank label"),
        ))
    }
    pub(super) async fn push(&mut self, triple: Triple) -> Result<(), ReadError<S::Error>> {
        let before = self.budget.spent();
        self.budget.triple(&Row::of(&triple))?;
        self.budget.give_back_rows_to(before);
        self.sink.emit(triple).await.map_err(ReadError::Access)?;
        self.budget.check(0)?;
        Ok(())
    }
    pub(super) async fn edge(
        &mut self,
        s: &Subject,
        ns: &str,
        p: &str,
        o: Term,
    ) -> Result<(), ReadError<S::Error>> {
        self.push(Triple::new(s.clone(), iri(ns, p), o)).await
    }
    pub(super) async fn property(
        &mut self,
        p: &ObjectPropertyExpression,
        depth: usize,
    ) -> Result<Term, ReadError<S::Error>> {
        self.budget.check(depth)?;
        match p {
            ObjectPropertyExpression::Named(v) => Ok(Term::Iri(v.clone())),
            ObjectPropertyExpression::InverseOf(v) => {
                let node = self.blank(depth)?;
                self.edge(&node, OWL, "inverseOf", Term::Iri(v.clone()))
                    .await?;
                Ok(term(&node))
            }
        }
    }
    pub(super) async fn negative_assertion(
        &mut self,
        source: &Individual,
        property: Term,
        target_field: &str,
        target: Term,
    ) -> Result<Triple, ReadError<S::Error>> {
        let node = self.blank(1)?;
        self.edge(
            &node,
            OWL,
            "sourceIndividual",
            crate::assertions::individual_term(source),
        )
        .await?;
        self.edge(&node, OWL, "assertionProperty", property).await?;
        self.edge(&node, OWL, target_field, target).await?;
        Ok(Triple::new(
            node,
            iri(RDF, "type"),
            Term::Iri(iri(OWL, "NegativePropertyAssertion")),
        ))
    }

    pub(super) async fn restriction_subject(
        &mut self,
        depth: usize,
    ) -> Result<Subject, ReadError<S::Error>> {
        let node = self.blank(depth)?;
        self.edge(&node, RDF, "type", Term::Iri(iri(OWL, "Restriction")))
            .await?;
        Ok(node)
    }

    pub(super) async fn restriction_node(
        &mut self,
        property: &ObjectPropertyExpression,
        depth: usize,
    ) -> Result<Subject, ReadError<S::Error>> {
        let node = self.restriction_subject(depth).await?;
        let property = self.property(property, depth + 1).await?;
        self.edge(&node, OWL, "onProperty", property).await?;
        Ok(node)
    }

    pub(super) async fn cardinality_edge(
        &mut self,
        node: &Subject,
        expression: &ClassExpression,
        qualified: bool,
        cardinality: &owl_structural_model::Cardinality,
    ) -> Result<(), ReadError<S::Error>> {
        use ClassExpression::*;
        let predicate = match (expression, qualified) {
            (ObjectMinCardinality { .. } | DataMinCardinality { .. }, false) => "minCardinality",
            (ObjectMinCardinality { .. } | DataMinCardinality { .. }, true) => {
                "minQualifiedCardinality"
            }
            (ObjectMaxCardinality { .. } | DataMaxCardinality { .. }, false) => "maxCardinality",
            (ObjectMaxCardinality { .. } | DataMaxCardinality { .. }, true) => {
                "maxQualifiedCardinality"
            }
            (_, false) => "cardinality",
            (_, true) => "qualifiedCardinality",
        };
        let datatype =
            crate::vocabulary(xsd_datatypes::XsdNumericDatatype::NonNegativeInteger.iri());
        let value =
            Literal::typed(cardinality.as_str(), datatype).expect("fixed typed literal metadata");
        self.edge(node, OWL, predicate, Term::Literal(value)).await
    }
    pub(super) async fn chain(
        &mut self,
        properties: &[ObjectPropertyExpression],
    ) -> Result<Term, ReadError<S::Error>> {
        let mut tail = Term::Iri(iri(RDF, "nil"));
        for property in properties.iter().rev() {
            self.budget.check(0)?;
            let cell = self.blank(1)?;
            let head = self.property(property, 1).await?;
            tail = self.list_cell(&cell, head, tail).await?;
        }
        Ok(tail)
    }
    pub(super) async fn list_cell(
        &mut self,
        cell: &Subject,
        member: Term,
        tail: Term,
    ) -> Result<Term, ReadError<S::Error>> {
        self.edge(cell, RDF, "first", member).await?;
        self.edge(cell, RDF, "rest", tail).await?;
        Ok(term(cell))
    }
    pub(super) async fn data_property_list(
        &mut self,
        properties: &[Iri<String>],
        depth: usize,
    ) -> Result<Term, ReadError<S::Error>> {
        let mut tail = Term::Iri(iri(RDF, "nil"));
        for property in properties.iter().rev() {
            let cell = self.blank(depth)?;
            tail = self
                .list_cell(&cell, Term::Iri(property.clone()), tail)
                .await?;
        }
        Ok(tail)
    }
    pub(super) async fn key(
        &mut self,
        properties: &owl_structural_model::KeyProperties,
    ) -> Result<Term, ReadError<S::Error>> {
        let mut tail = self
            .data_property_list(properties.data_properties(), 1)
            .await?;
        for property in properties.object_properties().iter().rev() {
            let cell = self.blank(1)?;
            let member = self.property(property, 1).await?;
            tail = self.list_cell(&cell, member, tail).await?;
        }
        Ok(tail)
    }
    pub(super) async fn reify(
        &mut self,
        base: &Triple,
        kind: &str,
        depth: usize,
    ) -> Result<Subject, ReadError<S::Error>> {
        let node = self.blank(depth)?;
        self.edge(&node, RDF, "type", Term::Iri(iri(OWL, kind)))
            .await?;
        self.edge(&node, OWL, "annotatedSource", term(base.subject()))
            .await?;
        self.edge(
            &node,
            OWL,
            "annotatedProperty",
            Term::Iri(base.predicate().clone()),
        )
        .await?;
        self.edge(&node, OWL, "annotatedTarget", base.object().clone())
            .await?;
        Ok(node)
    }
    pub(super) async fn annotations(
        &mut self,
        node: &Subject,
        annotations: &[Annotation],
        depth: usize,
    ) -> Result<(), ReadError<S::Error>> {
        let mut siblings = Siblings::of(annotations);
        for annotation in annotations {
            if siblings.is_first(annotation) {
                Box::pin(self.annotation(node, annotation, depth)).await?;
            }
        }
        Ok(())
    }
    pub(super) async fn annotation(
        &mut self,
        node: &Subject,
        a: &Annotation,
        depth: usize,
    ) -> Result<(), ReadError<S::Error>> {
        self.budget.node(depth)?;
        if structural_predicate(a.property()) {
            return Err(
                MappingError::Unsupported("structural predicate as annotation property").into(),
            );
        }
        let base = Triple::new(
            node.clone(),
            a.property().clone(),
            annotation_term(a.value()),
        );
        self.push(base.clone()).await?;
        if !a.annotations().is_empty() {
            let reified = self.reify(&base, "Annotation", depth + 1).await?;
            Box::pin(self.annotations(&reified, a.annotations().as_slice(), depth + 1)).await?;
        }
        Ok(())
    }
}
