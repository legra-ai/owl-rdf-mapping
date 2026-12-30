//! Left-over detection on the `RdfRead` route: a store with only subject,
//! predicate and object lookups, wrapped in a `TrackedGraph`, reports the
//! same left-over triples as an index does, in bounded memory.
#[path = "../support/mod.rs"]
mod support;

#[allow(dead_code)]
#[path = "../w3c/document.rs"]
mod document;

mod bounds;
mod contract;
mod dangling;
mod descriptors;
mod equivalence;
mod graphs;
mod headers;
mod routes;
mod scratch;
