//! A class expression whose operands are still to be read.
use crate::MappingError;
use crate::encode::{OWL, iri};
use owl_structural_model::{Cardinality, ClassExpression, ObjectPropertyExpression};
use rdf_structural_model::Term;

/// What one node says about a class, with its operands as terms.
pub(super) enum ClassShape {
    /// No operand is a class expression.
    Complete(ClassExpression),
    /// An intersection or union of the members of `list`.
    Joined { join: Join, list: Term },
    /// One class expression, `operand`, inside `around`.
    Around { around: Around, operand: Term },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Join {
    Intersection,
    Union,
}

impl Join {
    /// Per Tables 15 and 18 (OWL 1 DL compatibility), an empty intersection
    /// is `owl:Thing`, an empty union `owl:Nothing`, and a list of one its
    /// member.
    pub(super) fn of(
        self,
        mut members: Vec<ClassExpression>,
    ) -> Result<ClassExpression, MappingError> {
        match (self, members.len()) {
            (Self::Intersection, 0) => Ok(ClassExpression::named(iri(OWL, "Thing"))),
            (Self::Union, 0) => Ok(ClassExpression::named(iri(OWL, "Nothing"))),
            (_, 1) => Ok(members.remove(0)),
            (Self::Intersection, _) => ClassExpression::object_intersection_of(members)
                .map_err(|_| MappingError::Malformed("duplicate intersection operands")),
            (Self::Union, _) => ClassExpression::object_union_of(members)
                .map_err(|_| MappingError::Malformed("duplicate union operands")),
        }
    }
}

/// What stands around one class expression.
pub(super) enum Around {
    Complement,
    SomeValuesFrom(ObjectPropertyExpression),
    AllValuesFrom(ObjectPropertyExpression),
    Cardinality {
        bound: Bound,
        cardinality: Cardinality,
        property: ObjectPropertyExpression,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Bound {
    Min,
    Max,
    Exact,
}

impl Around {
    pub(super) fn class(self, operand: ClassExpression) -> ClassExpression {
        match self {
            Self::Complement => ClassExpression::object_complement_of(operand),
            Self::SomeValuesFrom(property) => {
                ClassExpression::object_some_values_from(property, operand)
            }
            Self::AllValuesFrom(property) => {
                ClassExpression::object_all_values_from(property, operand)
            }
            Self::Cardinality {
                bound,
                cardinality,
                property,
            } => {
                let filler = Box::new(operand);
                match bound {
                    Bound::Min => ClassExpression::ObjectMinCardinality {
                        cardinality,
                        property,
                        filler,
                    },
                    Bound::Max => ClassExpression::ObjectMaxCardinality {
                        cardinality,
                        property,
                        filler,
                    },
                    Bound::Exact => ClassExpression::ObjectExactCardinality {
                        cardinality,
                        property,
                        filler,
                    },
                }
            }
        }
    }
}
