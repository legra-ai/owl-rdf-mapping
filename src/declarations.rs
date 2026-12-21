//! Caller-supplied declaration context from outside the selected document.
use std::{convert::Infallible, future::Future};

use iri_rfc3987::Iri;
use owl_structural_model::EntityKind;

/// The entity kinds an IRI is declared as: a set of at most six kinds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct DeclaredKinds(u8);

impl DeclaredKinds {
    /// No declaration.
    #[must_use]
    pub const fn empty() -> Self {
        Self(0)
    }

    /// This set plus `kind`.
    #[must_use]
    pub const fn with(self, kind: EntityKind) -> Self {
        Self(self.0 | Self::bit(kind))
    }

    /// The union of both sets.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// The kinds in both sets.
    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// The kinds of this set not in `other`.
    #[must_use]
    pub const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Every kind in the set.
    pub(crate) fn kinds(self) -> impl Iterator<Item = EntityKind> {
        [
            EntityKind::Class,
            EntityKind::ObjectProperty,
            EntityKind::DataProperty,
            EntityKind::AnnotationProperty,
            EntityKind::NamedIndividual,
            EntityKind::Datatype,
        ]
        .into_iter()
        .filter(move |kind| self.contains(*kind))
    }

    /// True when `kind` is declared.
    #[must_use]
    pub const fn contains(self, kind: EntityKind) -> bool {
        self.0 & Self::bit(kind) != 0
    }

    /// True when no kind is declared.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The set as its stored bit pattern.
    pub(crate) const fn bits(self) -> u8 {
        self.0
    }

    /// A set from its stored bit pattern; unknown bits are dropped.
    pub(crate) const fn from_bits(bits: u8) -> Self {
        Self(bits & 0b11_1111)
    }

    const fn bit(kind: EntityKind) -> u8 {
        match kind {
            EntityKind::Class => 1,
            EntityKind::ObjectProperty => 2,
            EntityKind::DataProperty => 4,
            EntityKind::AnnotationProperty => 8,
            EntityKind::NamedIndividual => 16,
            EntityKind::Datatype => 32,
        }
    }
}

impl FromIterator<EntityKind> for DeclaredKinds {
    fn from_iter<T: IntoIterator<Item = EntityKind>>(iter: T) -> Self {
        iter.into_iter().fold(Self::empty(), Self::with)
    }
}

/// Asynchronous lookup of declarations made outside the selected document,
/// typically in its imports closure.
///
/// The reverse mapping types properties, classes and datatypes from their
/// declarations (Mapping §3.1.3 and §3.2). Declarations in the selected
/// document graph are read from that graph; this lookup supplies the rest,
/// one IRI at a time, so no caller has to materialize a closure-wide set or
/// layer foreign triples under the document. The result for an IRI is the
/// union of both sources. A future ontology registry or pool can implement
/// this trait over persistent storage.
///
/// A lookup fails with its own [`Error`](Self::Error), whatever the graph
/// reader's error type is; a read reports it as
/// [`ReadError::Declarations`](crate::ReadError::Declarations), apart from
/// the graph's own failures in `ReadError::Access`. A lookup answered from
/// memory names [`Infallible`], and the read's error is then plain
/// `ReadError<E>`.
pub trait DeclarationLookup: Sync {
    /// Why a lookup failed; [`Infallible`] when it cannot.
    type Error: Send;

    /// The kinds `entity` is declared as outside the document.
    fn declared_kinds(
        &self,
        entity: &Iri<String>,
    ) -> impl Future<Output = Result<DeclaredKinds, Self::Error>> + Send;

    /// Whether this lookup also holds every declaration of the selected
    /// graph, so a declaration absent here is absent there too and the
    /// graph need not be probed for it. False unless the caller says so,
    /// through [`CoveringDeclarations`].
    fn covers_graph(&self) -> bool {
        false
    }
}

/// A declaration lookup the caller vouches for: it holds every declaration
/// of the graph being read as well as those made outside it, as a table
/// collected from the whole imports closure (the document included) does.
/// Typing probes are then answered from the lookup alone.
#[derive(Debug, Clone, Copy)]
pub struct CoveringDeclarations<'a, L>(&'a L);

impl<'a, L> CoveringDeclarations<'a, L> {
    /// Vouch that `lookup` holds every declaration of the graph being read.
    #[must_use]
    pub const fn new(lookup: &'a L) -> Self {
        Self(lookup)
    }
}

impl<L: DeclarationLookup> DeclarationLookup for CoveringDeclarations<'_, L> {
    type Error = L::Error;

    fn declared_kinds(
        &self,
        entity: &Iri<String>,
    ) -> impl Future<Output = Result<DeclaredKinds, L::Error>> + Send {
        self.0.declared_kinds(entity)
    }

    fn covers_graph(&self) -> bool {
        true
    }
}

/// No declaration context beyond the selected document itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct DocumentDeclarations;

impl DeclarationLookup for DocumentDeclarations {
    type Error = Infallible;

    async fn declared_kinds(&self, _entity: &Iri<String>) -> Result<DeclaredKinds, Infallible> {
        Ok(DeclaredKinds::empty())
    }
}
