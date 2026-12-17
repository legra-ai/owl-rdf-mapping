//! Borrowed validation of the n-ary relation axioms before any triple is
//! emitted, charging the depths their forward mapping uses.
use owl_structural_model::Axiom;

use super::Input;
use crate::MappingError;

impl Input<'_> {
    /// Validate the operands of `axiom` when it is an n-ary relation axiom;
    /// `Ok(false)` when it is not one.
    pub(super) fn relation(&mut self, axiom: &Axiom) -> Result<bool, MappingError> {
        match axiom {
            Axiom::SameIndividual { individuals, .. } => {
                for individual in individuals.as_slice() {
                    self.individual(individual, 1)?;
                }
            }
            Axiom::DifferentIndividuals { individuals, .. } => {
                let depth = Self::operand_depth(axiom, individuals.as_slice().len());
                for individual in individuals.as_slice() {
                    self.individual(individual, depth)?;
                }
            }
            Axiom::EquivalentClasses { classes, .. } => {
                for (index, class) in classes.as_slice().iter().enumerate() {
                    for _ in 0..Self::translations(index, classes.as_slice().len()) {
                        self.expression(class, 1)?;
                    }
                }
            }
            Axiom::InverseObjectProperties { properties, .. } => {
                for property in properties.as_slice() {
                    self.property(property, 1)?;
                }
            }
            Axiom::EquivalentObjectProperties { properties, .. } => {
                for (index, property) in properties.as_slice().iter().enumerate() {
                    for _ in 0..Self::translations(index, properties.as_slice().len()) {
                        self.property(property, 1)?;
                    }
                }
            }
            Axiom::DisjointObjectProperties { properties, .. } => {
                let depth = Self::operand_depth(axiom, properties.as_slice().len());
                for property in properties.as_slice() {
                    self.property(property, depth)?;
                }
            }
            Axiom::EquivalentDataProperties { properties, .. }
            | Axiom::DisjointDataProperties { properties, .. } => {
                let depth = Self::operand_depth(axiom, properties.as_slice().len());
                for property in properties.as_slice() {
                    self.budget.node(depth)?;
                    self.iri(property)?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// How often the pairwise chain translates operand `index` of `len`
    /// structural operands: interior ones appear in two main triples.
    fn translations(index: usize, len: usize) -> usize {
        if index == 0 || index + 1 == len { 1 } else { 2 }
    }

    /// Members of an `owl:members` descriptor (disjointness or difference
    /// over more than two operands) sit one level deeper than main-triple
    /// operands.
    fn operand_depth(axiom: &Axiom, operands: usize) -> usize {
        let descriptor = matches!(
            axiom,
            Axiom::DisjointObjectProperties { .. }
                | Axiom::DisjointDataProperties { .. }
                | Axiom::DifferentIndividuals { .. }
        );
        if descriptor && operands > 2 { 2 } else { 1 }
    }
}
