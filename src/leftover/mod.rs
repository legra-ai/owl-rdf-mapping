//! Left-over detection for graphs read through [`crate::RdfRead`] alone.
//!
//! A store that only answers subject, predicate and object lookups has no
//! entry numbers to hang consumed marks on. [`TrackedGraph`] wraps such a
//! store and finds the triples no item consumed with sorts that spill to
//! disk, so its memory does not grow with the graph.
//! [`WithoutLeftoverDetection`] is the explicit way to read without that
//! work, at the price of the completeness guarantee.
mod budget;
mod cursor;
mod error;
mod identity;
mod late;
mod marks;
mod recorder;
mod spilled;
mod stats;
mod tracked;
mod unchecked;
mod window;

pub use budget::LeftoverBudget;
pub use cursor::TrackedCursor;
pub use error::TrackedReadError;
pub use identity::TripleIdentity;
pub use stats::LeftoverStats;
pub use tracked::TrackedGraph;
pub use unchecked::{UncheckedCursor, WithoutLeftoverDetection};
