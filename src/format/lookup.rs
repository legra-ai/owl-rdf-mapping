//! The registry's declaration context as the mapper's declaration lookup.

use iri_rfc3987::Iri;
use owl_structural_model::{DeclarationContext, DeclarationLookupError, EntityKind};

use super::guesses::Guesses;
use crate::{DeclarationLookup, DeclaredKinds, index::KindsOfProperty};

/// Answers the mapper's lookups from a [`DeclarationContext`], and from a guess
/// where that is allowed and nothing declares a property.
///
/// A failed lookup is the context's own error, which the mapper's reader
/// hands back as `ReadError::Declarations`, apart from a failure of the
/// graph it reads. The entry being read yields no axiom.
pub(super) struct ContextLookup<'a, 'document, D> {
    context: &'a D,
    guesses: Option<&'a Guesses<'document>>,
}

impl<'a, 'document, D> ContextLookup<'a, 'document, D> {
    pub(super) const fn new(context: &'a D, guesses: Option<&'a Guesses<'document>>) -> Self {
        Self { context, guesses }
    }
}

impl<D: DeclarationContext> DeclarationLookup for ContextLookup<'_, '_, D> {
    type Error = DeclarationLookupError;

    async fn declared_kinds(
        &self,
        entity: &Iri<String>,
    ) -> Result<DeclaredKinds, DeclarationLookupError> {
        let mut kinds = self.context.declared_kinds(entity).await?;
        if let Some(guesses) = self.guesses
            && !kinds.any_property()
            && guesses.is_annotation(entity, self.context).await?
        {
            kinds = kinds.with(EntityKind::AnnotationProperty);
        }
        Ok(kinds.iter().collect())
    }
}
