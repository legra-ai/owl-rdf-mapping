//! Positive assertion typing and the non-injective RDF inverse normalization.
use crate::decode::Decoder;
use crate::encode::{OWL, RDF, RDFS, iri};
use crate::{MappingError, Pattern, RdfRead, ReadError};
use iri_rfc3987::Iri;
use owl_structural_model::{
    AnnotationSubject, AnnotationValue, Axiom, EntityKind, Individual, ObjectPropertyExpression,
    VocabularyTerm,
};
use rdf_structural_model::{Subject, Term, Triple};

pub(crate) fn declaration_kind(value: &Iri<String>) -> Option<EntityKind> {
    [
        (EntityKind::Class, OWL, "Class"),
        (EntityKind::ObjectProperty, OWL, "ObjectProperty"),
        (EntityKind::DataProperty, OWL, "DatatypeProperty"),
        (EntityKind::AnnotationProperty, OWL, "AnnotationProperty"),
        (EntityKind::NamedIndividual, OWL, "NamedIndividual"),
        (EntityKind::Datatype, RDFS, "Datatype"),
    ]
    .into_iter()
    .find(|(_, ns, name)| value == &iri(ns, name))
    .map(|v| v.0)
}
pub(crate) fn ambiguous_class(value: &Iri<String>) -> bool {
    declaration_kind(value).is_some()
        || characteristic_type(value).is_some()
        || ["Restriction", "Axiom", "Annotation", "Ontology"]
            .iter()
            .any(|v| value == &iri(OWL, v))
        || value == &iri(RDF, "List")
}
pub(crate) fn assertion_predicate(value: &Iri<String>) -> Result<(), MappingError> {
    if [
        iri(RDF, "type"),
        iri(RDFS, "subClassOf"),
        iri(RDFS, "subPropertyOf"),
        iri(RDFS, "domain"),
        iri(RDFS, "range"),
        iri(OWL, "propertyChainAxiom"),
        iri(OWL, "hasKey"),
    ]
    .contains(value)
    {
        return Err(MappingError::Unsupported(
            "assertion predicate collides with a structural mapping rule",
        ));
    }
    Ok(())
}
pub(crate) fn annotation_assertion_predicate(value: &Iri<String>) -> Result<(), MappingError> {
    assertion_predicate(value)?;
    if crate::encode::structural_predicate(value) {
        return Err(MappingError::Unsupported(
            "structural predicate as annotation property",
        ));
    }
    Ok(())
}

pub(crate) fn annotation_value(term: &Term) -> Result<AnnotationValue, MappingError> {
    Ok(match term {
        Term::Iri(v) => AnnotationValue::Iri(v.clone()),
        Term::Literal(v) => {
            crate::preflight::check_literal(v)?;
            AnnotationValue::Literal(v.clone())
        }
        Term::BlankNode(v) => AnnotationValue::AnonymousIndividual(v.clone()),
        _ => return Err(MappingError::Unsupported("annotation value")),
    })
}

pub(crate) fn named_individual(value: &Individual) -> Result<&Iri<String>, MappingError> {
    match value {
        Individual::Named(v) => Ok(v),
        Individual::Anonymous(_) => {
            Err(MappingError::Unsupported("anonymous assertion individual"))
        }
    }
}
pub(crate) enum PropertyKind {
    Object,
    Data,
    Annotation,
}
pub(crate) fn characteristic_type(value: &Iri<String>) -> Option<&str> {
    match value.as_str().strip_prefix(OWL)? {
        local @ ("FunctionalProperty"
        | "InverseFunctionalProperty"
        | "ReflexiveProperty"
        | "IrreflexiveProperty"
        | "SymmetricProperty"
        | "AsymmetricProperty"
        | "TransitiveProperty") => Some(local),
        _ => None,
    }
}

pub(crate) fn object_property_characteristic(
    role: ObjectPropertyExpression,
    class: &str,
) -> Result<Axiom, MappingError> {
    Ok(match class {
        "FunctionalProperty" => Axiom::functional_object_property(role),
        "InverseFunctionalProperty" => Axiom::inverse_functional_object_property(role),
        "ReflexiveProperty" => Axiom::reflexive_object_property(role),
        "IrreflexiveProperty" => Axiom::irreflexive_object_property(role),
        "SymmetricProperty" => Axiom::symmetric_object_property(role),
        "AsymmetricProperty" => Axiom::asymmetric_object_property(role),
        "TransitiveProperty" => Axiom::transitive_object_property(role),
        _ => return Err(MappingError::Malformed("unknown property characteristic")),
    })
}

impl<R: RdfRead> Decoder<'_, R> {
    pub(crate) async fn named_property_characteristic(
        &mut self,
        property: &Iri<String>,
        class: &str,
    ) -> Result<Axiom, ReadError<R::Error>> {
        self.budget.node(1)?;
        match self.property_kind(property).await? {
            PropertyKind::Object => Ok(object_property_characteristic(
                ObjectPropertyExpression::named(property.clone()),
                class,
            )?),
            PropertyKind::Data if class == "FunctionalProperty" => {
                Ok(Axiom::functional_data_property(property.clone()))
            }
            PropertyKind::Data | PropertyKind::Annotation => {
                Err(MappingError::PropertyTyping(property.to_string()).into())
            }
        }
    }

    pub(crate) async fn property_kind(
        &mut self,
        property: &Iri<String>,
    ) -> Result<PropertyKind, ReadError<R::Error>> {
        let types = self
            .rows(Pattern {
                subject: Some(Subject::Iri(property.clone())),
                predicate: Some(iri(RDF, "type")),
                object: None,
            })
            .await?;
        let has = |name: &str| {
            types
                .iter()
                .any(|t| t.object() == &Term::Iri(iri(OWL, name)))
        };
        match (
            has("ObjectProperty"),
            has("DatatypeProperty"),
            has("AnnotationProperty"),
        ) {
            (true, false, false) => Ok(PropertyKind::Object),
            (false, true, false) => Ok(PropertyKind::Data),
            (false, false, true) => Ok(PropertyKind::Annotation),
            _ => Err(MappingError::PropertyTyping(property.to_string()).into()),
        }
    }
    async fn assertion_class(&mut self, value: &Iri<String>) -> Result<(), ReadError<R::Error>> {
        if ambiguous_class(value) {
            return Err(MappingError::Unsupported(
                "class assertion collides with reserved RDF mapping type",
            )
            .into());
        }
        let types = self
            .rows(Pattern {
                subject: Some(Subject::Iri(value.clone())),
                predicate: Some(iri(RDF, "type")),
                object: None,
            })
            .await?;
        let datatype = value == &iri(RDFS, "Literal")
            || owl_structural_model::OwlDatatype::from_iri(value).is_some()
            || types
                .iter()
                .any(|t| t.object() == &Term::Iri(iri(RDFS, "Datatype")));
        let class = [iri(OWL, "Thing"), iri(OWL, "Nothing")].contains(value)
            || types
                .iter()
                .any(|t| t.object() == &Term::Iri(iri(OWL, "Class")));
        if !class || datatype {
            return Err(MappingError::Malformed(
                "class assertion requires unconflicted class declaration",
            )
            .into());
        }
        Ok(())
    }
    pub(crate) async fn positive_assertion(
        &mut self,
        root: &Triple,
    ) -> Result<Axiom, ReadError<R::Error>> {
        self.budget.node(1)?;
        if root.predicate() == &iri(RDF, "type") {
            let source = named_source(root.subject())?;
            if let Term::Iri(value) = root.object() {
                self.assertion_class(value).await?;
            }
            let class = self
                .expression(root.object().clone(), 1, &mut Vec::new())
                .await?;
            return Ok(Axiom::class_assertion(
                class,
                Individual::named(source.clone()),
            ));
        }
        match self.property_kind(root.predicate()).await? {
            PropertyKind::Object => {
                let source = named_source(root.subject())?;
                let Term::Iri(target) = root.object() else {
                    return Err(MappingError::Malformed(
                        "object assertion requires named resource target",
                    )
                    .into());
                };
                self.budget.node(1)?;
                Ok(Axiom::object_property_assertion(
                    ObjectPropertyExpression::named(root.predicate().clone()),
                    Individual::named(source.clone()),
                    Individual::named(target.clone()),
                ))
            }
            PropertyKind::Data => {
                let source = named_source(root.subject())?;
                let Term::Literal(value) = root.object() else {
                    return Err(
                        MappingError::Malformed("data assertion requires literal target").into(),
                    );
                };
                crate::preflight::check_literal(value)?;
                self.budget.node(1)?;
                Ok(Axiom::data_property_assertion(
                    root.predicate().clone(),
                    Individual::named(source.clone()),
                    value.clone(),
                ))
            }
            PropertyKind::Annotation => {
                annotation_assertion_predicate(root.predicate())?;
                let subject = match root.subject() {
                    Subject::Iri(v) => AnnotationSubject::Iri(v.clone()),
                    Subject::BlankNode(v) => AnnotationSubject::AnonymousIndividual(v.clone()),
                    Subject::Extension(v) => match *v {},
                };
                self.budget.node(1)?;
                Ok(Axiom::AnnotationAssertion {
                    property: root.predicate().clone(),
                    subject,
                    value: annotation_value(root.object())?,
                    annotations: Default::default(),
                })
            }
        }
    }
}

fn named_source(subject: &Subject) -> Result<&Iri<String>, MappingError> {
    match subject {
        Subject::Iri(v) => Ok(v),
        _ => Err(MappingError::Unsupported("anonymous assertion individual")),
    }
}
