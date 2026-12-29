//! What to do with a property that nothing declares.

use std::{fmt::Debug, sync::Arc};

use iri_rfc3987::Iri;
use owl_structural_model::{DocumentLocation, EntityKind};

/// What happens to a property that neither the document nor its imports
/// declare.
///
/// OWL 2 needs the declaration, also for an annotation property ([Mapping to
/// RDF Graphs, §3.1.3 and Table 10]), so by default a statement with such a
/// property is refused. Many ontologies forget it for properties such as
/// `dct:title`.
///
/// [`ReadAsAnnotation`](Self::ReadAsAnnotation) is a rule of this crate, not of
/// the W3C. It reads such a property as an annotation property if
///
/// - it describes an ontology, or a class, datatype or property that the same
///   document declares; and
/// - it is nowhere in the logic: not in a restriction, domain, range, chain, key
///   or another axiom about properties.
///
/// The document and its imports count together for both. A property that only
/// describes individuals stays refused, because it may as well be an object or
/// data property, and so does a class without a declaration.
///
/// A declaration in the document or an import always comes first. What a
/// document that *imports* this one declares is not known here.
///
/// The OWL API reads every property without a declaration as an annotation
/// property, and doesn't say so.
///
/// [Mapping to RDF Graphs, §3.1.3 and Table 10]: https://www.w3.org/TR/owl2-mapping-to-rdf/#Parsing_of_Annotations
#[derive(Debug, Clone, Default)]
pub enum UndeclaredProperties {
    /// A statement with such a property has no meaning in OWL 2;
    /// [`MappingRefusals`](super::MappingRefusals) says what happens to it.
    #[default]
    Refuse,
    /// The property is read as an annotation property if the rule above allows
    /// it, and the observer is told of each one.
    ReadAsAnnotation(Arc<dyn UndeclaredPropertyObserver>),
}

/// Is told of each property that a document uses to describe an ontology, a
/// class or a property without declaring it.
///
/// The call is made between two items of the document's stream, once for each
/// property of a document, so it must return promptly.
pub trait UndeclaredPropertyObserver: Debug + Send + Sync {
    /// Takes one property.
    fn undeclared(&self, property: UndeclaredProperty<'_>);
}

/// A property that a document uses to describe an ontology, a class or a
/// property without declaring it, and how it was read.
#[derive(Debug, Clone, Copy)]
pub struct UndeclaredProperty<'a> {
    pub(super) location: &'a DocumentLocation,
    pub(super) property: &'a Iri<String>,
    pub(super) statements: u64,
    pub(super) reading: PropertyReading,
}

/// How a property was read that its document does not declare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PropertyReading {
    /// As an annotation property, because nothing declares it.
    Annotation,
    /// As this kind, because an import declares it so. The statements that
    /// look like annotations are assertions about individuals.
    Declared(EntityKind),
}

impl<'a> UndeclaredProperty<'a> {
    /// The document that uses the property.
    #[must_use]
    pub const fn location(&self) -> &'a DocumentLocation {
        self.location
    }

    /// The property.
    #[must_use]
    pub const fn property(&self) -> &'a Iri<String> {
        self.property
    }

    /// How many statements of the document have the property.
    #[must_use]
    pub const fn statements(&self) -> u64 {
        self.statements
    }

    /// How it was read.
    #[must_use]
    pub const fn reading(&self) -> PropertyReading {
        self.reading
    }
}
