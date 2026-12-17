//! Reserved vocabulary with an implicit OWL 2 declaration.
use crate::encode::{OWL, RDFS};
use iri_rfc3987::Iri;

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
        Self::MEMBERS.iter().any(|(namespace, local)| {
            iri.as_str()
                .strip_prefix(namespace)
                .is_some_and(|rest| rest == *local)
        })
    }
}
