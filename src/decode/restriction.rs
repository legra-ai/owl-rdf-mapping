//! Property restrictions on classes (Mapping Tables 13 and 15).
use super::class_shape::{Around, ClassShape};
use super::{Decoder, allowed, one, optional};
use crate::DeclarationLookup;
use crate::assertions::PropertyKind;
use crate::encode::name;
use crate::encode::{OWL, RDF, XSD_BOOLEAN};
use crate::{ExpectedProperty, MappingError, RdfRead, ReadError, Row};
use iri_rfc3987::Iri;
use owl_structural_model::{ClassExpression, ObjectPropertyExpression};
use rdf_structural_model::{Literal, Term};

/// The statements of one `owl:Restriction` node.
#[derive(Debug, Clone, Copy)]
pub(super) struct Restriction<'r> {
    pub(super) property: Option<&'r Term>,
    pub(super) properties: Option<&'r Term>,
    pub(super) some: Option<&'r Term>,
    pub(super) all: Option<&'r Term>,
    pub(super) value: Option<&'r Term>,
    pub(super) has_self: Option<&'r Term>,
    pub(super) on_class: Option<&'r Term>,
    pub(super) on_data_range: Option<&'r Term>,
}

/// The property of a restriction that could be of either kind.
pub(super) enum RestrictedProperty {
    Object(ObjectPropertyExpression),
    Data(Iri<String>),
}

/// `someValuesFrom` or `allValuesFrom`, with what it states.
#[derive(Debug, Clone, Copy)]
struct Quantifier<'r> {
    filler: &'r Term,
    existential: bool,
}

impl<'r> Restriction<'r> {
    fn of(rows: &'r [Row<'_>]) -> Result<Self, MappingError> {
        allowed(
            rows,
            &[
                (RDF, "type"),
                (OWL, "onProperty"),
                (OWL, "onProperties"),
                (OWL, "someValuesFrom"),
                (OWL, "allValuesFrom"),
                (OWL, "hasValue"),
                (OWL, "hasSelf"),
                (OWL, "onClass"),
                (OWL, "onDataRange"),
                (OWL, "minCardinality"),
                (OWL, "maxCardinality"),
                (OWL, "cardinality"),
                (OWL, "minQualifiedCardinality"),
                (OWL, "maxQualifiedCardinality"),
                (OWL, "qualifiedCardinality"),
            ],
        )?;
        if one(rows, RDF, "type")? != name(OWL, "Restriction") {
            return Err(MappingError::Malformed("restriction type required"));
        }
        Ok(Self {
            property: optional(rows, OWL, "onProperty")?,
            properties: optional(rows, OWL, "onProperties")?,
            some: optional(rows, OWL, "someValuesFrom")?,
            all: optional(rows, OWL, "allValuesFrom")?,
            value: optional(rows, OWL, "hasValue")?,
            has_self: optional(rows, OWL, "hasSelf")?,
            on_class: optional(rows, OWL, "onClass")?,
            on_data_range: optional(rows, OWL, "onDataRange")?,
        })
    }

    pub(super) fn on_property(&self) -> Result<&'r Term, MappingError> {
        self.property
            .ok_or(MappingError::Malformed("required mapping triple missing"))
    }

    /// The quantifier, if it is the only operator.
    const fn quantifier(&self) -> Option<Quantifier<'r>> {
        match (self.some, self.all, self.value, self.has_self) {
            (Some(filler), None, None, None) => Some(Quantifier {
                filler,
                existential: true,
            }),
            (None, Some(filler), None, None) => Some(Quantifier {
                filler,
                existential: false,
            }),
            _ => None,
        }
    }

    /// The literal of `owl:hasValue`, if that is the only operator.
    const fn literal(&self) -> Option<&'r Literal> {
        match (self.some, self.all, self.value, self.has_self) {
            (None, None, Some(Term::Literal(value)), None) => Some(value),
            _ => None,
        }
    }
}

impl Quantifier<'_> {
    fn over(&self, property: ObjectPropertyExpression) -> ClassShape {
        let around = if self.existential {
            Around::SomeValuesFrom(property)
        } else {
            Around::AllValuesFrom(property)
        };
        ClassShape::Around {
            around,
            operand: self.filler.clone(),
        }
    }
}

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    /// What the blank `owl:Restriction` node of `rows` states.
    pub(super) async fn restriction_shape(
        &mut self,
        rows: &[Row<'_>],
        depth: usize,
    ) -> Result<ClassShape, ReadError<R::Error, D::Error>> {
        let restriction = Restriction::of(rows)?;
        if let Some(bound) = restriction.cardinality(rows)? {
            return self.cardinality_shape(&restriction, bound, depth).await;
        }
        if restriction.on_class.is_some() || restriction.on_data_range.is_some() {
            return Err(MappingError::Malformed(
                "onClass or onDataRange requires qualified cardinality",
            )
            .into());
        }
        let quantifier = restriction.quantifier();
        if let Some(list) = restriction.properties {
            let Some(quantifier) = quantifier.filter(|_| restriction.property.is_none()) else {
                return Err(MappingError::Malformed(
                    "onProperties requires a single data quantifier and no onProperty",
                )
                .into());
            };
            let members = self.data_properties(list, depth + 1).await?;
            return self.quantified_data(members, quantifier, depth).await;
        }
        let property = restriction.on_property()?;
        match quantifier {
            Some(quantifier) => match self.quantified_property(property, depth).await? {
                RestrictedProperty::Data(property) => {
                    self.quantified_data(vec![property], quantifier, depth)
                        .await
                }
                RestrictedProperty::Object(property) => Ok(quantifier.over(property)),
            },
            None => match restriction.literal() {
                Some(value) => self.data_value(property, value, depth).await,
                None => self.object_value(property, &restriction, depth).await,
            }
            .map(ClassShape::Complete),
        }
    }

    async fn quantified_data(
        &mut self,
        properties: Vec<Iri<String>>,
        quantifier: Quantifier<'_>,
        depth: usize,
    ) -> Result<ClassShape, ReadError<R::Error, D::Error>> {
        self.data_quantifier(
            properties,
            quantifier.filler,
            quantifier.existential,
            depth + 1,
        )
        .await
        .map(ClassShape::Complete)
    }

    async fn quantified_property(
        &mut self,
        property: &Term,
        depth: usize,
    ) -> Result<RestrictedProperty, ReadError<R::Error, D::Error>> {
        let Term::Iri(name) = property else {
            let property = self.property(property, depth + 1).await?;
            return Ok(RestrictedProperty::Object(property));
        };
        self.budget.node(depth + 1)?;
        match self
            .property_kind(name, ExpectedProperty::ObjectOrData)
            .await?
        {
            PropertyKind::Data => Ok(RestrictedProperty::Data(name.clone())),
            PropertyKind::Object => Ok(RestrictedProperty::Object(
                ObjectPropertyExpression::named(name.clone()),
            )),
            PropertyKind::Annotation => {
                Err(MappingError::property_typing(ExpectedProperty::ObjectOrData, name).into())
            }
        }
    }

    /// `hasValue` with a literal.
    async fn data_value(
        &mut self,
        property: &Term,
        value: &Literal,
        depth: usize,
    ) -> Result<ClassExpression, ReadError<R::Error, D::Error>> {
        self.budget.node(depth + 1)?;
        let Term::Iri(property) = property else {
            return Err(MappingError::Malformed("data restriction property must be IRI").into());
        };
        match self.property_kind(property, ExpectedProperty::Data).await? {
            PropertyKind::Data => {}
            PropertyKind::Object => {
                return Err(MappingError::Malformed("individual resource required").into());
            }
            PropertyKind::Annotation => {
                return Err(MappingError::property_typing(ExpectedProperty::Data, property).into());
            }
        }
        self.budget.node(depth + 1)?;
        crate::preflight::check_literal(value)?;
        Ok(ClassExpression::data_has_value(
            property.clone(),
            value.clone(),
        ))
    }

    /// `hasValue` with an individual, or `hasSelf`.
    async fn object_value(
        &mut self,
        property: &Term,
        restriction: &Restriction<'_>,
        depth: usize,
    ) -> Result<ClassExpression, ReadError<R::Error, D::Error>> {
        let property = self.property(property, depth + 1).await?;
        match (
            restriction.some,
            restriction.all,
            restriction.value,
            restriction.has_self,
        ) {
            (None, None, Some(value), None) => {
                self.budget.node(depth + 1)?;
                Ok(ClassExpression::object_has_value(
                    property,
                    crate::assertions::individual(value)?,
                ))
            }
            (None, None, None, Some(Term::Literal(literal)))
                if literal.lexical() == "true"
                    && literal.metadata().datatype().as_str() == XSD_BOOLEAN =>
            {
                Ok(ClassExpression::object_has_self(property))
            }
            (None, None, None, Some(_)) => {
                Err(MappingError::Malformed("canonical owl:hasSelf true literal required").into())
            }
            _ => Err(MappingError::Malformed("exactly one restriction operator required").into()),
        }
    }
}
