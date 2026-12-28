//! One statement the RDF mapping refused, as an observer sees it.

use std::fmt::Debug;

use owl_structural_model::DocumentLocation;
use rdf_structural_model::Triple;

use crate::MappingError;

/// Why the RDF mapping refused a statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum RefusalKind {
    /// A property is not declared as a kind its use accepts, or is declared
    /// as several kinds.
    PropertyDeclaration,
    /// A class is not declared as a class, or also as a datatype.
    ClassDeclaration,
    /// A datatype is not declared as a datatype, or also as a class.
    DatatypeDeclaration,
    /// No OWL 2 DL structure uses the statement.
    LeftOver,
    /// An annotation names a statement the document does not contain.
    AnnotatedStatementAbsent,
    /// A structural node carries several values where one is allowed.
    Ambiguous,
    /// The statement belongs to a structure that is malformed or that the
    /// mapping does not support.
    Malformed,
}

impl RefusalKind {
    fn of(error: &MappingError) -> Self {
        match error {
            MappingError::PropertyTyping { .. } => Self::PropertyDeclaration,
            MappingError::ClassTyping(_) => Self::ClassDeclaration,
            MappingError::DatatypeTyping(_) => Self::DatatypeDeclaration,
            MappingError::Unconsumed => Self::LeftOver,
            MappingError::AnnotatedTripleAbsent => Self::AnnotatedStatementAbsent,
            MappingError::Ambiguous(_) => Self::Ambiguous,
            _ => Self::Malformed,
        }
    }
}

/// A statement the RDF mapping refused: where it is, what it says and why
/// no axiom came of it.
#[derive(Debug, Clone, Copy)]
pub struct RefusedStatement<'a> {
    location: &'a DocumentLocation,
    statement: &'a Triple,
    error: &'a MappingError,
}

impl<'a> RefusedStatement<'a> {
    pub(super) fn new(
        location: &'a DocumentLocation,
        statement: &'a Triple,
        error: &'a MappingError,
    ) -> Self {
        Self {
            location,
            statement,
            error,
        }
    }

    /// The document holding the statement.
    #[must_use]
    pub fn location(&self) -> &'a DocumentLocation {
        self.location
    }

    /// The refused main triple. A statement about a class expression is
    /// named by the triple the expression hangs from.
    #[must_use]
    pub fn statement(&self) -> &'a Triple {
        self.statement
    }

    /// Why it was refused.
    #[must_use]
    pub fn kind(&self) -> RefusalKind {
        RefusalKind::of(self.error)
    }

    /// The IRI of the term whose declaration is missing or conflicting, for
    /// the three declaration kinds.
    #[must_use]
    pub fn undeclared(&self) -> Option<&'a str> {
        match self.error {
            MappingError::PropertyTyping { property, .. } => Some(property),
            MappingError::ClassTyping(iri) | MappingError::DatatypeTyping(iri) => Some(iri),
            _ => None,
        }
    }

    /// The mapper's own message.
    #[must_use]
    pub fn message(&self) -> String {
        self.error.to_string()
    }
}

/// Sees every statement the RDF mapping refuses, while the document is
/// being read.
///
/// The call is made between two items of the document's stream, so it must
/// return promptly: count, keep the first few, or hand the statement to a
/// bounded channel. An ontology can refuse most of its statements, so an
/// observer never keeps them all.
pub trait RefusalObserver: Debug + Send + Sync {
    /// Take one refused statement.
    fn refused(&self, refusal: RefusedStatement<'_>);
}
