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
                let depth = if individuals.as_slice().len() == 2 {
                    1
                } else {
                    2
                };
                for individual in individuals.as_slice() {
                    self.individual(individual, depth)?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
