//! Rows served by an [`crate::RdfRead`] backend without copying their terms.
use std::fmt;
use std::sync::Arc;

use iri_rfc3987::Iri;
use rdf_structural_model::{Subject, Term, Triple};

/// One RDF triple served by a reader.
///
/// A backend that holds its terms interned, as an in-memory index holds
/// them per document, lends them for the lifetime `'a` of the read: serving
/// a row copies three references, not three strings. A backend that builds
/// its terms per row shares them instead. Owned terms are made only where
/// an item leaves the mapping, by [`Self::to_triple`] or by cloning one term
/// into an axiom.
#[derive(Clone)]
pub struct Row<'a>(Terms<'a>);

#[derive(Clone)]
enum Terms<'a> {
    Lent {
        subject: &'a Subject,
        predicate: &'a Iri<String>,
        object: &'a Term,
    },
    Shared(Arc<Triple>),
}

impl<'a> Row<'a> {
    /// A row lending terms the backend keeps for `'a`.
    #[must_use]
    pub fn lent(subject: &'a Subject, predicate: &'a Iri<String>, object: &'a Term) -> Self {
        Self(Terms::Lent {
            subject,
            predicate,
            object,
        })
    }

    /// A row lending the terms of a stored triple.
    #[must_use]
    pub fn of(triple: &'a Triple) -> Self {
        Self::lent(triple.subject(), triple.predicate(), triple.object())
    }

    /// A row owning a triple built for it, shared by its clones.
    #[must_use]
    pub fn shared(triple: Triple) -> Self {
        Self(Terms::Shared(Arc::new(triple)))
    }

    /// The subject.
    #[must_use]
    pub fn subject(&self) -> &Subject {
        match &self.0 {
            Terms::Lent { subject, .. } => subject,
            Terms::Shared(triple) => triple.subject(),
        }
    }

    /// The predicate.
    #[must_use]
    pub fn predicate(&self) -> &Iri<String> {
        match &self.0 {
            Terms::Lent { predicate, .. } => predicate,
            Terms::Shared(triple) => triple.predicate(),
        }
    }

    /// The object.
    #[must_use]
    pub fn object(&self) -> &Term {
        match &self.0 {
            Terms::Lent { object, .. } => object,
            Terms::Shared(triple) => triple.object(),
        }
    }

    /// The owned triple, for output past the mapping.
    #[must_use]
    pub fn to_triple(&self) -> Triple {
        match &self.0 {
            Terms::Lent {
                subject,
                predicate,
                object,
            } => Triple::new((*subject).clone(), (*predicate).clone(), (*object).clone()),
            Terms::Shared(triple) => Triple::clone(triple),
        }
    }

    /// Whether this row states `triple`.
    #[must_use]
    pub fn states(&self, triple: &Triple) -> bool {
        self.subject() == triple.subject()
            && self.predicate() == triple.predicate()
            && self.object() == triple.object()
    }

    /// Whether both rows lend the very same terms: equal without comparing
    /// their strings.
    fn same_terms(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (
                Terms::Lent {
                    subject,
                    predicate,
                    object,
                },
                Terms::Lent {
                    subject: their_subject,
                    predicate: their_predicate,
                    object: their_object,
                },
            ) => {
                std::ptr::eq(*subject, *their_subject)
                    && std::ptr::eq(*predicate, *their_predicate)
                    && std::ptr::eq(*object, *their_object)
            }
            (Terms::Shared(one), Terms::Shared(two)) => Arc::ptr_eq(one, two),
            _ => false,
        }
    }
}

impl PartialEq for Row<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.same_terms(other)
            || (self.subject() == other.subject()
                && self.predicate() == other.predicate()
                && self.object() == other.object())
    }
}

impl Eq for Row<'_> {}

impl PartialEq<Triple> for Row<'_> {
    fn eq(&self, other: &Triple) -> bool {
        self.states(other)
    }
}

impl fmt::Debug for Row<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("Row")
            .field(self.subject())
            .field(self.predicate())
            .field(self.object())
            .finish()
    }
}

impl<'a> From<&'a Triple> for Row<'a> {
    fn from(triple: &'a Triple) -> Self {
        Self::of(triple)
    }
}

impl From<Triple> for Row<'_> {
    fn from(triple: Triple) -> Self {
        Self::shared(triple)
    }
}
