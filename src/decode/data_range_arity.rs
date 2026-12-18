//! Data-range arity in the RDF mapping (OWL 2 §7, §8.4).
//!
//! The RDF mapping spells an n-ary datatype by its IRI alone; the number of
//! data properties in `DataSomeValuesFrom`/`DataAllValuesFrom` gives its
//! arity. The decoder maps every range as unary and then lifts it to the
//! property count here.

use owl_structural_model::{DataArity, DataRange, OperandSet};

use crate::MappingError;

/// An n-ary range where OWL 2 requires a unary one.
pub(super) const UNARY_DATA_RANGE: &str = "a unary data range";

const UNARY_ONLY_RANGE: &str = "a data range of arity equal to the number of data properties (DataOneOf and \
     DatatypeRestriction are unary)";

/// Lift a range parsed as unary to the arity of its restriction.
pub(super) trait DataRangeArity: Sized {
    /// Return the range at `properties` arity; one property keeps it unary.
    fn at_property_count(self, properties: usize) -> Result<Self, MappingError>;
}

impl DataRangeArity for DataRange {
    fn at_property_count(self, properties: usize) -> Result<Self, MappingError> {
        let arity = DataArity::try_new(properties)
            .map_err(|_| MappingError::Malformed("at least one data property"))?;
        if arity.is_unary() {
            return Ok(self);
        }
        self.lift(arity)
    }
}

trait LiftArity: Sized {
    fn lift(self, arity: DataArity) -> Result<Self, MappingError>;
}

impl LiftArity for DataRange {
    fn lift(self, arity: DataArity) -> Result<Self, MappingError> {
        match self {
            Self::Datatype(datatype) => Self::nary_datatype(datatype, arity)
                .map_err(|_| MappingError::Malformed(UNARY_ONLY_RANGE)),
            Self::NaryDatatype { .. } if self.arity() == arity => Ok(self),
            Self::DataIntersectionOf(operands) => {
                Self::data_intersection_of(lift_operands(operands, arity)?)
                    .map_err(|_| MappingError::Malformed(UNARY_ONLY_RANGE))
            }
            Self::DataUnionOf(operands) => Self::data_union_of(lift_operands(operands, arity)?)
                .map_err(|_| MappingError::Malformed(UNARY_ONLY_RANGE)),
            Self::DataComplementOf(operand) => Ok(Self::data_complement_of(operand.lift(arity)?)),
            Self::NaryDatatype { .. } | Self::DataOneOf(_) | Self::DatatypeRestriction { .. } => {
                Err(MappingError::Malformed(UNARY_ONLY_RANGE))
            }
        }
    }
}

fn lift_operands(
    operands: OperandSet<DataRange, 2>,
    arity: DataArity,
) -> Result<Vec<DataRange>, MappingError> {
    // bounded: operands of one data range, already charged to the decoder's
    // node budget.
    operands
        .as_slice()
        .iter()
        .cloned()
        .map(|operand| operand.lift(arity))
        .collect()
}
