//! Positive assertion typing and the non-injective RDF inverse normalization.
use crate::DeclarationLookup;
use crate::Row;
use crate::decode::{Decoder, one, optional};
use crate::encode::{Name, name};
use crate::encode::{OWL, RDF, RDFS, term_ref};
use crate::{DeclaredKinds, ExpectedProperty, MappingError, Pattern, RdfRead, ReadError};
use iri_rfc3987::Iri;
use owl_structural_model::{
    AnnotationSubject, AnnotationValue, Axiom, AxiomAnnotations, EntityKind, Individual,
    ObjectPropertyExpression, VocabularyTerm,
};
use rdf_structural_model::{Subject, Term};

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
    .find(|(_, ns, local)| value == name(ns, local))
    .map(|v| v.0)
}
/// The `rdf:type` object that declares an entity of `kind` (Mapping Table
/// 7), the inverse of [`declaration_kind`].
pub(crate) fn declaration_type(kind: EntityKind) -> &'static Term {
    match kind {
        EntityKind::Class => term_ref(OWL, "Class"),
        EntityKind::ObjectProperty => term_ref(OWL, "ObjectProperty"),
        EntityKind::DataProperty => term_ref(OWL, "DatatypeProperty"),
        EntityKind::AnnotationProperty => term_ref(OWL, "AnnotationProperty"),
        EntityKind::NamedIndividual => term_ref(OWL, "NamedIndividual"),
        EntityKind::Datatype => term_ref(RDFS, "Datatype"),
    }
}

pub(crate) fn ambiguous_class(value: &Iri<String>) -> bool {
    declaration_kind(value).is_some()
        || characteristic_type(value).is_some()
        || [
            "Restriction",
            "Axiom",
            "Annotation",
            "Ontology",
            "NegativePropertyAssertion",
            "AllDisjointClasses",
            "AllDisjointProperties",
            "AllDifferent",
        ]
        .iter()
        .any(|v| value == name(OWL, v))
        || value == name(RDF, "List")
}
pub(crate) fn assertion_predicate(value: &Iri<String>) -> Result<(), MappingError> {
    if Name::any(
        &[
            name(RDF, "type"),
            name(RDFS, "subClassOf"),
            name(RDFS, "subPropertyOf"),
            name(RDFS, "domain"),
            name(RDFS, "range"),
            name(OWL, "propertyChainAxiom"),
            name(OWL, "hasKey"),
            name(OWL, "equivalentClass"),
            name(OWL, "disjointWith"),
            name(OWL, "disjointUnionOf"),
        ],
        value,
    ) {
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

pub(crate) fn individual_subject(value: &Individual) -> Subject {
    match value {
        Individual::Named(iri) => Subject::Iri(iri.clone()),
        Individual::Anonymous(blank) => Subject::BlankNode(blank.clone()),
    }
}

fn source_individual(subject: &Subject) -> Individual {
    match subject {
        Subject::Iri(iri) => Individual::Named(iri.clone()),
        Subject::BlankNode(blank) => Individual::Anonymous(blank.clone()),
        Subject::Extension(value) => match *value {},
    }
}

pub(crate) fn individual_term(value: &Individual) -> Term {
    match value {
        Individual::Named(iri) => Term::Iri(iri.clone()),
        Individual::Anonymous(blank) => Term::BlankNode(blank.clone()),
    }
}

pub(crate) fn individual(value: &Term) -> Result<Individual, MappingError> {
    match value {
        Term::Iri(iri) => Ok(Individual::Named(iri.clone())),
        Term::BlankNode(blank) => Ok(Individual::Anonymous(blank.clone())),
        _ => Err(MappingError::Malformed("individual resource required")),
    }
}

pub(crate) const NEGATIVE_FIELDS: [&str; 4] = [
    "sourceIndividual",
    "assertionProperty",
    "targetIndividual",
    "targetValue",
];

pub(crate) fn negative_field(predicate: &Iri<String>) -> bool {
    predicate
        .as_str()
        .strip_prefix(OWL)
        .is_some_and(|name| NEGATIVE_FIELDS.contains(&name))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PropertyKind {
    Object,
    Data,
    Annotation,
}
impl PropertyKind {
    /// This kind, as the expectation of a pattern that requires it.
    pub(crate) const fn expected(self) -> ExpectedProperty {
        match self {
            Self::Object => ExpectedProperty::Object,
            Self::Data => ExpectedProperty::Data,
            Self::Annotation => ExpectedProperty::Annotation,
        }
    }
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

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    pub(crate) async fn negative_assertion(
        &mut self,
    ) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        let node = self.main.subject();
        if !matches!(node, Subject::BlankNode(_)) {
            return Err(
                MappingError::Malformed("negative assertion descriptor must be blank").into(),
            );
        }
        self.budget.node(1)?;
        let rows = self
            .rows(Pattern {
                subject: Some(node),
                ..Pattern::default()
            })
            .await?;
        if one(&rows, RDF, "type")? != self.main.object() {
            return Err(MappingError::Malformed("wrong negative assertion descriptor type").into());
        }
        self.budget.node(2)?;
        let source = individual(one(&rows, OWL, "sourceIndividual")?)?;
        let property = one(&rows, OWL, "assertionProperty")?;
        self.budget.node(2)?;
        let axiom = match (
            optional(&rows, OWL, "targetIndividual")?,
            optional(&rows, OWL, "targetValue")?,
        ) {
            (Some(target), None) => {
                let target = individual(target)?;
                let property = self.property(property, 2).await?;
                Axiom::negative_object_property_assertion(property, source, target)
            }
            (None, Some(Term::Literal(value))) => {
                let Term::Iri(property) = property else {
                    return Err(MappingError::Malformed(
                        "negative data assertion property must be IRI",
                    )
                    .into());
                };
                self.budget.node(2)?;
                if !matches!(
                    self.property_kind(property, ExpectedProperty::Data).await?,
                    PropertyKind::Data
                ) {
                    return Err(
                        MappingError::property_typing(ExpectedProperty::Data, property).into(),
                    );
                }
                crate::preflight::check_literal(value)?;
                Axiom::NegativeDataPropertyAssertion {
                    property: property.clone(),
                    source,
                    value: value.clone(),
                    annotations: AxiomAnnotations::empty(),
                }
            }
            _ => {
                return Err(MappingError::Malformed(
                    "negative assertion requires exactly one well-typed target",
                )
                .into());
            }
        };
        let mut path = vec![node.clone()];
        let mut annotations = Vec::new();
        for row in rows {
            if row.predicate() != name(RDF, "type") && !negative_field(row.predicate()) {
                annotations.push(self.attached_annotation(&row, 1, &mut path).await?);
            }
        }
        Ok(axiom.with_annotations(AxiomAnnotations::new(annotations)))
    }

    pub(crate) async fn named_property_characteristic(
        &mut self,
        property: &Iri<String>,
        class: &str,
    ) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        self.budget.node(1)?;
        let expected = if class == "FunctionalProperty" {
            ExpectedProperty::ObjectOrData
        } else {
            ExpectedProperty::Object
        };
        match self.property_kind(property, expected).await? {
            PropertyKind::Object => Ok(object_property_characteristic(
                ObjectPropertyExpression::named(property.clone()),
                class,
            )?),
            PropertyKind::Data if class == "FunctionalProperty" => {
                Ok(Axiom::functional_data_property(property.clone()))
            }
            PropertyKind::Data | PropertyKind::Annotation => {
                Err(MappingError::property_typing(expected, property).into())
            }
        }
    }

    /// The declared kind of `property`; `expected` names the kinds the
    /// calling pattern accepts, for the refusal when no single kind is
    /// declared.
    pub(crate) async fn property_kind(
        &mut self,
        property: &Iri<String>,
        expected: ExpectedProperty,
    ) -> Result<PropertyKind, ReadError<R::Error, D::Error>> {
        if crate::reserved::BuiltinAnnotationProperty::contains(property) {
            return Ok(PropertyKind::Annotation);
        }
        let property_kinds = DeclaredKinds::empty()
            .with(EntityKind::ObjectProperty)
            .with(EntityKind::DataProperty)
            .with(EntityKind::AnnotationProperty);
        let kinds = self.declared_as(property, property_kinds).await?;
        match (
            kinds.contains(EntityKind::ObjectProperty),
            kinds.contains(EntityKind::DataProperty),
            kinds.contains(EntityKind::AnnotationProperty),
        ) {
            (true, false, false) => Ok(PropertyKind::Object),
            (false, true, false) => Ok(PropertyKind::Data),
            (false, false, true) => Ok(PropertyKind::Annotation),
            _ => Err(MappingError::property_typing(expected, property).into()),
        }
    }
    async fn assertion_class(
        &mut self,
        value: &Iri<String>,
    ) -> Result<(), ReadError<R::Error, D::Error>> {
        if ambiguous_class(value) {
            return Err(MappingError::Unsupported(
                "class assertion collides with reserved RDF mapping type",
            )
            .into());
        }
        let datatype = value == name(RDFS, "Literal")
            || owl_structural_model::OwlDatatype::from_iri(value).is_some()
            || self.is_declared(value, EntityKind::Datatype).await?;
        let class = Name::any(&[name(OWL, "Thing"), name(OWL, "Nothing")], value)
            || self.is_declared(value, EntityKind::Class).await?;
        if !class || datatype {
            return Err(MappingError::ClassTyping(value.to_string()).into());
        }
        Ok(())
    }
    pub(crate) async fn positive_assertion(
        &mut self,
        root: &Row<'_>,
    ) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        self.budget.node(1)?;
        if root.predicate() == name(RDF, "type") {
            let source = source_individual(root.subject());
            if let Term::Iri(value) = root.object() {
                self.assertion_class(value).await?;
            }
            let class = self
                .expression(root.object().clone(), 1, &mut Vec::new())
                .await?;
            return Ok(Axiom::class_assertion(class, source));
        }
        match self
            .property_kind(root.predicate(), ExpectedProperty::Any)
            .await?
        {
            PropertyKind::Object => {
                let source = source_individual(root.subject());
                let target = individual(root.object())?;
                self.budget.node(1)?;
                Ok(Axiom::object_property_assertion(
                    ObjectPropertyExpression::named(root.predicate().clone()),
                    source,
                    target,
                ))
            }
            PropertyKind::Data => {
                let source = source_individual(root.subject());
                let Term::Literal(value) = root.object() else {
                    return Err(
                        MappingError::Malformed("data assertion requires literal target").into(),
                    );
                };
                crate::preflight::check_literal(value)?;
                self.budget.node(1)?;
                Ok(Axiom::data_property_assertion(
                    root.predicate().clone(),
                    source,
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
