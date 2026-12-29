//! Which properties without a declaration one document reads as annotation
//! properties.

use std::sync::{Mutex, OnceLock, PoisonError};

use hashbrown::HashMap;
use iri_rfc3987::Iri;
use owl_structural_model::{
    DeclarationContext, DeclarationFacts, DeclarationLookupError, DocumentLocation, EntityKind,
};
use rdf_structural_model::Subject;

use super::{PropertyReading, UndeclaredProperty, UndeclaredPropertyObserver};
use crate::index::{KindsOfProperty, MemoryQuadIndex, UndeclaredUse};

/// The guesses for one document, each made and reported once.
///
/// The uses in the document are looked up when a property turns up that
/// nothing declares, so a document without one does not pay for them.
pub(super) struct Guesses<'a> {
    index: &'a MemoryQuadIndex,
    declared: &'a DeclarationFacts,
    location: &'a DocumentLocation,
    observer: &'a dyn UndeclaredPropertyObserver,
    uses: OnceLock<HashMap<&'a Iri<String>, UndeclaredUse>>,
    // bounded: the properties of one document without a declaration in it.
    decided: Mutex<HashMap<Iri<String>, bool>>,
}

impl<'a> Guesses<'a> {
    pub(super) fn new(
        index: &'a MemoryQuadIndex,
        declared: &'a DeclarationFacts,
        location: &'a DocumentLocation,
        observer: &'a dyn UndeclaredPropertyObserver,
    ) -> Self {
        Self {
            index,
            declared,
            location,
            observer,
            uses: OnceLock::new(),
            decided: Mutex::default(),
        }
    }

    /// Whether `property`, which no import declares as a property, is read as
    /// an annotation property.
    pub(super) async fn is_annotation<D: DeclarationContext>(
        &self,
        property: &Iri<String>,
        imports: &D,
    ) -> Result<bool, DeclarationLookupError> {
        // The mapper also asks for classes, and for the properties that the
        // document itself declares.
        if !self.index.has_predicate(property) || self.declared.kinds_of(property).any_property() {
            return Ok(false);
        }
        if let Some(known) = self.decision(property) {
            return Ok(known);
        }
        let Some(here) = self.use_of(property) else {
            return Ok(false);
        };
        let everywhere = here.usage.union(imports.property_use(property).await?);
        let annotation = everywhere.annotates() && !everywhere.is_in_logic();
        if self.decide(property, annotation) && annotation {
            self.report(property, here, PropertyReading::Annotation);
        }
        Ok(annotation)
    }

    /// Reports `property` if the statement about `subject` looks like an
    /// annotation while an import declares the property as `kind`.
    /// `is_ontology` says that the subject is the ontology.
    pub(super) fn read_as_declared(
        &self,
        subject: &Subject,
        is_ontology: bool,
        property: &Iri<String>,
        kind: EntityKind,
    ) {
        let describes = is_ontology
            || matches!(subject, Subject::Iri(iri)
                if self.declared.kinds_of(iri).described_by_annotations());
        if describes
            && !self.declared.kinds_of(property).any_property()
            && let Some(here) = self.use_of(property)
            && self.decide(property, false)
        {
            self.report(property, here, PropertyReading::Declared(kind));
        }
    }

    fn use_of(&self, property: &Iri<String>) -> Option<UndeclaredUse> {
        let uses = self
            .uses
            .get_or_init(|| self.index.undeclared_uses(self.declared));
        uses.get(property).copied()
    }

    fn decision(&self, property: &Iri<String>) -> Option<bool> {
        let decided = self.decided.lock().unwrap_or_else(PoisonError::into_inner);
        decided.get(property).copied()
    }

    /// Keeps the decision; `false` if there already was one.
    fn decide(&self, property: &Iri<String>, annotation: bool) -> bool {
        let mut decided = self.decided.lock().unwrap_or_else(PoisonError::into_inner);
        decided.insert(property.clone(), annotation).is_none()
    }

    fn report(&self, property: &Iri<String>, here: UndeclaredUse, reading: PropertyReading) {
        self.observer.undeclared(UndeclaredProperty {
            location: self.location,
            property,
            statements: here.statements,
            reading,
        });
    }
}
