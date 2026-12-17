//! N-ary relation axioms (Mapping Table 1): the pairwise main-triple chain of
//! the equivalence axioms (classes, properties, individuals), and the `owl:members` descriptors of
//! `owl:AllDifferent` and `owl:AllDisjointProperties`. Operands are encoded one at a time, immediately before
//! the main triple that first names them; nothing is buffered.
use iri_rfc3987::Iri;
use owl_structural_model::{Annotation, ClassExpression, Individual, ObjectPropertyExpression};
use rdf_structural_model::{Term, Triple};

use super::encoder::Encoder;
use super::terms::{OWL, RDF, iri};
use super::vocabulary::subject;
use crate::{ReadError, TripleSink};

/// The operands of one n-ary relation axiom, borrowed from the axiom.
#[derive(Debug, Clone, Copy)]
pub(super) enum RelationOperands<'a> {
    /// Individuals of `SameIndividual` or `DifferentIndividuals`.
    Individuals(&'a [Individual]),
    /// Object property expressions of a property relation.
    ObjectProperties(&'a [ObjectPropertyExpression]),
    /// Data properties of a property relation.
    DataProperties(&'a [Iri<String>]),
    /// Class expressions of `EquivalentClasses`.
    Classes(&'a [ClassExpression]),
}

impl RelationOperands<'_> {
    /// Number of operands.
    fn len(self) -> usize {
        match self {
            Self::Individuals(operands) => operands.len(),
            Self::ObjectProperties(operands) => operands.len(),
            Self::DataProperties(operands) => operands.len(),
            Self::Classes(operands) => operands.len(),
        }
    }

    /// Whether operands translate to fresh structure (anonymous class or
    /// inverse property expressions). Such a blank node may be the object of
    /// at most one triple (Mapping §3), so an operand shared by two pairwise
    /// main triples is translated once for each.
    fn translates_to_structure(self) -> bool {
        matches!(self, Self::ObjectProperties(_) | Self::Classes(_))
    }
}

impl<S: TripleSink> Encoder<'_, S> {
    /// Encode operand `index` at `depth`, streaming any triples it needs.
    async fn operand(
        &mut self,
        operands: RelationOperands<'_>,
        index: usize,
        depth: usize,
    ) -> Result<Term, ReadError<S::Error>> {
        match operands {
            RelationOperands::Classes(values) => {
                Box::pin(self.expression(&values[index], depth)).await
            }
            RelationOperands::Individuals(values) => {
                self.budget.node(depth)?;
                Ok(crate::assertions::individual_term(&values[index]))
            }
            RelationOperands::ObjectProperties(values) => {
                self.budget.node(depth)?;
                self.property(&values[index], depth).await
            }
            RelationOperands::DataProperties(values) => {
                self.budget.node(depth)?;
                Ok(Term::Iri(values[index].clone()))
            }
        }
    }

    /// Table 1's pairwise form `T(x1) owl:p T(x2) . … T(xn-1) owl:p T(xn)`.
    /// Every main triple but the last is emitted and annotated here; the last is
    /// returned for the caller to emit and annotate as the axiom's root. An
    /// interior operand that translates to structure is translated afresh
    /// for its second main triple.
    pub(super) async fn pairwise(
        &mut self,
        operands: RelationOperands<'_>,
        predicate: &str,
        annotations: &[Annotation],
    ) -> Result<Triple, ReadError<S::Error>> {
        let mut left = self.operand(operands, 0, 1).await?;
        let mut index = 1;
        loop {
            let right = self.operand(operands, index, 1).await?;
            let main = Triple::new(subject(&left)?, iri(OWL, predicate), right.clone());
            index += 1;
            if index == operands.len() {
                return Ok(main);
            }
            self.annotated(main, annotations).await?;
            left = if operands.translates_to_structure() {
                self.operand(operands, index - 1, 1).await?
            } else {
                right
            };
        }
    }

    /// `_:x rdf:type kind . _:x owl:members T(SEQ x1 … xn)`; the type triple
    /// is returned as the root, whose annotations attach to `_:x` directly.
    pub(super) async fn members(
        &mut self,
        operands: RelationOperands<'_>,
        kind: &str,
    ) -> Result<Triple, ReadError<S::Error>> {
        let node = self.blank(1)?;
        let mut list = Term::Iri(iri(RDF, "nil"));
        for index in (0..operands.len()).rev() {
            let cell = self.blank(2)?;
            let member = self.operand(operands, index, 2).await?;
            list = self.list_cell(&cell, member, list).await?;
        }
        self.edge(&node, OWL, "members", list).await?;
        Ok(Triple::new(
            node,
            iri(RDF, "type"),
            Term::Iri(iri(OWL, kind)),
        ))
    }

    /// `owl:propertyDisjointWith` for two operands, else an
    /// `owl:AllDisjointProperties` descriptor.
    pub(super) async fn disjoint_properties(
        &mut self,
        operands: RelationOperands<'_>,
    ) -> Result<Triple, ReadError<S::Error>> {
        if operands.len() == 2 {
            self.pairwise(operands, "propertyDisjointWith", &[]).await
        } else {
            self.members(operands, "AllDisjointProperties").await
        }
    }

    /// Emit one main triple, then its `owl:Axiom` reification when annotated.
    async fn annotated(
        &mut self,
        main: Triple,
        annotations: &[Annotation],
    ) -> Result<(), ReadError<S::Error>> {
        self.push(main.clone()).await?;
        if !annotations.is_empty() {
            let node = self.reify(&main, "Axiom", 1).await?;
            Box::pin(self.annotations(&node, annotations, 1)).await?;
        }
        Ok(())
    }
}
