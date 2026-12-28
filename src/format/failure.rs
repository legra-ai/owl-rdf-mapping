//! Failures of the mapping as errors of a format.

use std::convert::Infallible;

use owl_structural_model::{DeclarationLookupError, FormatError};

use crate::{
    MappingError, ReadError,
    index::{IndexCodecError, IndexedReadError},
};

/// A failure that knows what kind of format error it is.
pub(super) trait Failure {
    /// The error of the kind that fits, with this failure as its source.
    fn into_format_error(self) -> FormatError;
}

impl MappingError {
    /// Whether this says that a statement has no meaning in OWL 2. Otherwise
    /// the mapping stopped before it knew, so the statement must not be left
    /// out as if it had none.
    ///
    /// No arm for the rest: a new variant has to be decided here.
    pub(super) const fn is_refusal(&self) -> bool {
        match self {
            Self::Limit(_) | Self::Cancelled => false,
            Self::Unsupported(_)
            | Self::Malformed(_)
            | Self::Cycle
            | Self::MissingOntologyHeader
            | Self::MultipleOntologyHeaders { .. }
            | Self::PropertyTyping { .. }
            | Self::Unconsumed
            | Self::AnnotatedTripleAbsent
            | Self::ClassTyping(_)
            | Self::DatatypeTyping(_)
            | Self::Ambiguous(_)
            | Self::ListTerminator(_) => true,
        }
    }
}

impl Failure for MappingError {
    fn into_format_error(self) -> FormatError {
        match self {
            Self::Limit(_) => FormatError::limit(self),
            Self::Cancelled => FormatError::decode(self),
            error => FormatError::refused(error),
        }
    }
}

impl Failure for IndexCodecError {
    fn into_format_error(self) -> FormatError {
        match self {
            // Every term can be written; only the size of an index in memory
            // is limited.
            Self::Encode(_) => FormatError::limit(self),
            Self::Decode(_) => FormatError::decode(self),
        }
    }
}

impl Failure for IndexedReadError<IndexCodecError> {
    fn into_format_error(self) -> FormatError {
        match self {
            Self::TermTooLarge { .. } | Self::TooManyOntologies { .. } => FormatError::limit(self),
            Self::Index(error) => error.into_format_error(),
            error => FormatError::decode(error),
        }
    }
}

impl Failure for DeclarationLookupError {
    fn into_format_error(self) -> FormatError {
        FormatError::decode(self)
    }
}

impl Failure for Infallible {
    fn into_format_error(self) -> FormatError {
        match self {}
    }
}

impl<E: Failure, L: Failure> Failure for ReadError<E, L> {
    fn into_format_error(self) -> FormatError {
        match self {
            Self::Mapping(error) => error.into_format_error(),
            Self::Access(error) => error.into_format_error(),
            Self::Declarations(error) => error.into_format_error(),
        }
    }
}
