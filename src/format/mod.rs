//! From the triples of an RDF document to the header and the items of an
//! ontology: the part that the formats of all RDF syntaxes have in common.

mod declarations;
mod document;
mod failure;
mod generator;
mod header;
mod header_node;
mod index;
mod lookup;
mod mapping;
mod name;
mod rdf_format;
mod refusals;
mod refused_statement;

pub use document::RdfDocument;
pub use mapping::MappedItems;
pub use rdf_format::RdfFormat;
pub use refusals::{MappingRefusals, RefusalTally};
pub use refused_statement::{RefusalKind, RefusalObserver, RefusedStatement};

type Cause = Box<dyn std::error::Error + Send + Sync>;
