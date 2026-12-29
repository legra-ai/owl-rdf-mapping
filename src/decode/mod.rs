//! Rooted, graph-scoped reverse mapping with explicit object-property typing.
mod annotations;
mod cardinality;
mod class_shape;
mod constructor;
mod data_range;
mod data_range_arity;
mod decoder;
mod enumeration;
mod expression;
mod header;
mod lists;
mod properties;
mod range_shape;
mod read;
mod relations;
mod restriction;
mod rows;
mod standalone;

pub(crate) use constructor::ClassConstructor;
pub(crate) use decoder::Decoder;
use properties::object_property_schema;
pub use read::read_axiom;
use rows::{allowed, nonnegative_integer};
pub(crate) use rows::{one, optional};
pub(crate) use standalone::StandaloneStructure;
