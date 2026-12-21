//! The in-memory table, bounded by the number of declared entities.
use crate::encode::name;

use std::convert::Infallible;

use hashbrown::HashMap;
use iri_rfc3987::Iri;
use rdf_structural_model::{Subject, Term, Triple};

use crate::assertions::declaration_kind;
use crate::encode::RDF;
use crate::{DeclarationLookup, DeclaredKinds};

/// The declared entity kinds of every IRI declared in a set of documents.
///
/// Memory is bounded by the vocabulary (the number of declared IRIs), not by
/// the number of triples: only `rdf:type` declaration triples are retained.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VocabularyTable {
    // bounded: one entry per declared IRI, the vocabulary bound of the table.
    // Keys are the bare IRI text: the parsed form's offsets are never needed.
    kinds: HashMap<Box<str>, DeclaredKinds>,
}

impl VocabularyTable {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Record `triple` when it declares a named entity; ignore it otherwise.
    pub fn observe(&mut self, triple: &Triple) {
        let (Subject::Iri(entity), Term::Iri(class)) = (triple.subject(), triple.object()) else {
            return;
        };
        if triple.predicate() != name(RDF, "type") {
            return;
        }
        if let Some(kind) =
            declaration_kind(class).or_else(|| crate::reserved::ImpliedDeclaration::kind(class))
        {
            self.declare_text(entity.as_str(), DeclaredKinds::empty().with(kind));
        }
    }

    /// Add `kinds` to the declarations of `entity`.
    pub fn declare(&mut self, entity: &Iri<String>, kinds: DeclaredKinds) {
        self.declare_text(entity.as_str(), kinds);
    }

    pub(super) fn declare_text(&mut self, entity: &str, kinds: DeclaredKinds) {
        match self.kinds.get_mut(entity) {
            Some(entry) => *entry = entry.union(kinds),
            None => {
                self.kinds.insert(entity.into(), kinds);
            }
        }
    }

    /// Unite another table into this one.
    pub fn merge(&mut self, other: Self) {
        if self.kinds.is_empty() {
            self.kinds = other.kinds;
            return;
        }
        for (entity, kinds) in other.kinds {
            match self.kinds.get_mut(&entity) {
                Some(entry) => *entry = entry.union(kinds),
                None => {
                    self.kinds.insert(entity, kinds);
                }
            }
        }
    }

    /// The kinds `entity` is declared as; empty when undeclared.
    #[must_use]
    pub fn kinds(&self, entity: &Iri<String>) -> DeclaredKinds {
        self.kinds.get(entity.as_str()).copied().unwrap_or_default()
    }

    /// Number of declared IRIs.
    #[must_use]
    pub fn len(&self) -> usize {
        self.kinds.len()
    }

    /// Whether no IRI is declared.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = (&str, DeclaredKinds)> {
        self.kinds.iter().map(|(entity, kinds)| (&**entity, *kinds))
    }
}

impl DeclarationLookup for VocabularyTable {
    type Error = Infallible;

    async fn declared_kinds(&self, entity: &Iri<String>) -> Result<DeclaredKinds, Infallible> {
        Ok(self.kinds(entity))
    }
}
