//! W3C OWL 2 Test Cases (OWL 2 DL species) whose RDF/XML documents the
//! whole-document reverse mapping (Mapping §3) must accept. Each fixture
//! under `tests/fixtures/w3c` named after a test case is one document of the
//! W3C test corpus, unchanged; the others are minimal spec-table examples.
#[path = "../support/mod.rs"]
mod support;

mod builtins;
mod class_axioms;
mod consumed;
mod document;
mod property_typing;
mod table14;
mod table15;
mod table18;
mod table4;
mod table5;
