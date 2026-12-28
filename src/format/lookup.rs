//! The registry's declaration context as the mapper's declaration lookup.

use iri_rfc3987::Iri;
use owl_structural_model::{DeclarationContext, DeclarationLookupError};

use crate::{DeclarationLookup, DeclaredKinds};

/// Answers the mapper's lookups from a [`DeclarationContext`].
///
/// A failed lookup is the context's own error, which the mapper's reader
/// hands back as `ReadError::Declarations`, apart from a failure of the
/// graph it reads. The entry being read yields no axiom.
pub(super) struct ContextLookup<D>(D);

impl<D> ContextLookup<D> {
    pub(super) fn new(context: D) -> Self {
        Self(context)
    }
}

impl<D: DeclarationContext> DeclarationLookup for ContextLookup<D> {
    type Error = DeclarationLookupError;

    async fn declared_kinds(
        &self,
        entity: &Iri<String>,
    ) -> Result<DeclaredKinds, DeclarationLookupError> {
        let kinds = self.0.declared_kinds(entity).await?;
        Ok(kinds.iter().collect())
    }
}
