//! Reserved vocabulary with an implicit OWL 2 declaration.
use crate::encode::{OWL, RDFS};
use iri_rfc3987::Iri;
use owl_structural_model::{EntityKind, OwlDatatype, VocabularyTerm};
use rdf_structural_model::Term;

/// The prefix every reserved IRI of the RDF, RDFS, OWL and XSD
/// vocabularies starts with: an IRI without it is no built-in entity, which
/// one comparison settles for almost every IRI of an ontology.
const W3C: &str = "http://www.w3.org/";

/// The built-in annotation properties of OWL 2.
///
/// [OWL 2 Structural Specification §5.5] and the declaration table of
/// [OWL 2 Mapping to RDF Graphs §3] treat these IRIs as implicitly declared
/// annotation properties in every ontology, so the reverse mapping never
/// requires an explicit `owl:AnnotationProperty` declaration for them.
///
/// [OWL 2 Structural Specification §5.5]: https://www.w3.org/TR/owl2-syntax/#Annotation_Properties
/// [OWL 2 Mapping to RDF Graphs §3]: https://www.w3.org/TR/owl2-mapping-to-rdf/#Mapping_from_RDF_Graphs_to_the_Structural_Specification
pub(crate) struct BuiltinAnnotationProperty;

impl BuiltinAnnotationProperty {
    const MEMBERS: [(&'static str, &'static str); 9] = [
        (RDFS, "label"),
        (RDFS, "comment"),
        (RDFS, "seeAlso"),
        (RDFS, "isDefinedBy"),
        (OWL, "deprecated"),
        (OWL, "versionInfo"),
        (OWL, "priorVersion"),
        (OWL, "backwardCompatibleWith"),
        (OWL, "incompatibleWith"),
    ];

    /// True when `iri` names a built-in annotation property.
    pub(crate) fn contains(iri: &Iri<String>) -> bool {
        iri.as_str().starts_with(W3C)
            && Self::MEMBERS.iter().any(|(namespace, local)| {
                iri.as_str()
                    .strip_prefix(namespace)
                    .is_some_and(|rest| rest == *local)
            })
    }
}

/// The built-in entities of OWL 2 whose declarations are implicitly
/// present in every ontology ([OWL 2 Structural Specification §5.8],
/// Table 5): `owl:Thing`, `owl:Nothing`, the top and bottom object and data
/// properties, `rdfs:Literal`, every datatype of the OWL 2 datatype map and
/// every built-in annotation property.
///
/// [OWL 2 Structural Specification §5.8]: https://www.w3.org/TR/owl2-syntax/#Entity_Declarations_and_Typing
pub(crate) struct BuiltinEntity;

impl BuiltinEntity {
    const NAMED: [(EntityKind, &'static str, &'static str); 7] = [
        (EntityKind::Class, OWL, "Thing"),
        (EntityKind::Class, OWL, "Nothing"),
        (EntityKind::ObjectProperty, OWL, "topObjectProperty"),
        (EntityKind::ObjectProperty, OWL, "bottomObjectProperty"),
        (EntityKind::DataProperty, OWL, "topDataProperty"),
        (EntityKind::DataProperty, OWL, "bottomDataProperty"),
        (EntityKind::Datatype, RDFS, "Literal"),
    ];

    /// The kind of the implicit declaration of `iri`, if it is built in.
    pub(crate) fn kind(iri: &Iri<String>) -> Option<EntityKind> {
        if !iri.as_str().starts_with(W3C) {
            return None;
        }
        if BuiltinAnnotationProperty::contains(iri) {
            return Some(EntityKind::AnnotationProperty);
        }
        if OwlDatatype::from_iri(iri).is_some() {
            return Some(EntityKind::Datatype);
        }
        Self::NAMED
            .iter()
            .find(|(_, namespace, local)| {
                iri.as_str()
                    .strip_prefix(namespace)
                    .is_some_and(|rest| rest == *local)
            })
            .map(|(kind, _, _)| *kind)
    }
}

/// Mapping §3.1.2 Table 6 (OWL 1 DL compatibility): `rdf:type` objects
/// whose triple implies a declaration, as if the declaration triple were
/// added to the graph.
pub(crate) struct ImpliedDeclaration;

impl ImpliedDeclaration {
    const TYPES: [(&'static str, EntityKind); 4] = [
        ("OntologyProperty", EntityKind::AnnotationProperty),
        ("InverseFunctionalProperty", EntityKind::ObjectProperty),
        ("TransitiveProperty", EntityKind::ObjectProperty),
        ("SymmetricProperty", EntityKind::ObjectProperty),
    ];

    /// The declaration kind `class` implies as the object of `rdf:type`.
    pub(crate) fn kind(class: &Iri<String>) -> Option<EntityKind> {
        let local = class.as_str().strip_prefix(OWL)?;
        Self::TYPES
            .iter()
            .find(|(name, _)| *name == local)
            .map(|(_, kind)| *kind)
    }

    /// The `rdf:type` objects that imply a declaration of `kind`.
    pub(crate) fn types(kind: EntityKind) -> impl Iterator<Item = &'static Term> {
        Self::TYPES
            .into_iter()
            .filter(move |(_, implied)| *implied == kind)
            .map(|(name, _)| crate::encode::term_ref(OWL, name))
    }

    /// The implying types of `kind` that precede `class` in the table: the
    /// first implying type present on an entity is the one whose triple
    /// stands for the added declaration.
    pub(crate) fn earlier_types(
        class: &Iri<String>,
        kind: EntityKind,
    ) -> impl Iterator<Item = Iri<String>> {
        let position = Self::TYPES
            .iter()
            .position(|(name, _)| class.as_str().strip_prefix(OWL) == Some(*name))
            .unwrap_or(0);
        Self::TYPES[..position]
            .iter()
            .filter(move |(_, implied)| *implied == kind)
            .map(|(name, _)| crate::encode::iri(OWL, name))
    }

    /// `owl:OntologyProperty`: the type whose triple is replaced by a
    /// declaration rather than kept beside it.
    pub(crate) fn replaces_triple(class: &Iri<String>) -> bool {
        class.as_str().strip_prefix(OWL) == Some("OntologyProperty")
    }
}

#[cfg(test)]
mod tests {
    use owl_structural_model::{OwlDatatype, VocabularyTerm};

    use super::{BuiltinAnnotationProperty, BuiltinEntity, W3C};

    #[test]
    fn every_builtin_iri_starts_with_the_w3c_prefix() {
        let annotations = BuiltinAnnotationProperty::MEMBERS.iter().map(|(ns, _)| *ns);
        let named = BuiltinEntity::NAMED.iter().map(|(_, ns, _)| *ns);
        for namespace in annotations.chain(named) {
            assert!(namespace.starts_with(W3C), "{namespace}");
        }
        for datatype in OwlDatatype::catalog() {
            assert!(datatype.as_str().starts_with(W3C), "{}", datatype.as_str());
        }
    }
}
