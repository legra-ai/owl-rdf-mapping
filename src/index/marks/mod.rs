//! One consumed mark per index entry, for the OWL 2 DL "no triples left"
//! check of a reverse mapping.
mod consumed;
mod error;
mod spilled;

pub use consumed::ConsumedMarks;
pub use error::MarksError;

#[cfg(test)]
mod tests;
