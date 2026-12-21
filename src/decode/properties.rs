//! Object-property typing, subproperties, domains and ranges.
use super::Decoder;
use super::data_range_arity::UNARY_DATA_RANGE;
use crate::DeclarationLookup;
use crate::encode::term;
use crate::{MappingError, RdfRead, ReadError};
use iri_rfc3987::Iri;
use owl_structural_model::{
    Axiom, ClassExpression, ObjectPropertyExpression, SubObjectPropertyExpression, UnaryDataRange,
};
use rdf_structural_model::{Subject, Term};

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    pub(super) async fn object_property(
        &mut self,
        property: &Iri<String>,
    ) -> Result<(), ReadError<R::Error, D::Error>> {
        if matches!(
            self.property_kind(property, crate::ExpectedProperty::Object)
                .await?,
            crate::assertions::PropertyKind::Object
        ) {
            Ok(())
        } else {
            Err(MappingError::property_typing(crate::ExpectedProperty::Object, property).into())
        }
    }
    pub(super) async fn simple_subproperty(
        &mut self,
    ) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        if matches!(self.main.subject(), Subject::BlankNode(_))
            || matches!(self.main.object(), Term::BlankNode(_))
        {
            let sub = self.property(&term(self.main.subject()), 1).await?;
            let sup = self.property(self.main.object(), 1).await?;
            return Ok(Axiom::sub_object_property_of(
                SubObjectPropertyExpression::Property(sub),
                sup,
            ));
        }
        use crate::assertions::PropertyKind;
        let (Subject::Iri(sub), Term::Iri(sup)) = (self.main.subject(), self.main.object()) else {
            return Err(MappingError::Unsupported("subproperty requires named operands").into());
        };
        self.budget.node(1)?;
        let sub_kind = self
            .property_kind(sub, crate::ExpectedProperty::Any)
            .await?;
        self.budget.node(1)?;
        let super_kind = self.property_kind(sup, sub_kind.expected()).await?;
        match (sub_kind, super_kind) {
            (PropertyKind::Object, PropertyKind::Object) => Ok(Axiom::sub_object_property_of(
                SubObjectPropertyExpression::Property(ObjectPropertyExpression::named(sub.clone())),
                ObjectPropertyExpression::named(sup.clone()),
            )),
            (PropertyKind::Data, PropertyKind::Data) => Ok(Axiom::SubDataPropertyOf {
                sub_property: sub.clone(),
                super_property: sup.clone(),
                annotations: Default::default(),
            }),
            (PropertyKind::Annotation, PropertyKind::Annotation) => {
                Ok(Axiom::SubAnnotationPropertyOf {
                    sub_property: sub.clone(),
                    super_property: sup.clone(),
                    annotations: Default::default(),
                })
            }
            _ => Err(MappingError::property_typing(sub_kind.expected(), sup).into()),
        }
    }

    pub(super) async fn named_property_domain_or_range(
        &mut self,
        property: &Iri<String>,
        target: &Term,
        is_domain: bool,
    ) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        use crate::assertions::PropertyKind;
        self.budget.node(1)?;
        let kind = self
            .property_kind(property, crate::ExpectedProperty::Any)
            .await?;
        if matches!(kind, PropertyKind::Data) && !is_domain {
            let range = UnaryDataRange::try_new(self.data_range(target, 1, &mut Vec::new()).await?)
                .map_err(|_| MappingError::Malformed(UNARY_DATA_RANGE))?;
            return Ok(Axiom::DataPropertyRange {
                property: property.clone(),
                range,
                annotations: Default::default(),
            });
        }
        if matches!(kind, PropertyKind::Annotation) {
            let Term::Iri(target) = target else {
                return Err(
                    MappingError::Unsupported("annotation schema requires a named target").into(),
                );
            };
            self.budget.node(1)?;
            return Ok(if is_domain {
                Axiom::AnnotationPropertyDomain {
                    property: property.clone(),
                    domain: target.clone(),
                    annotations: Default::default(),
                }
            } else {
                Axiom::AnnotationPropertyRange {
                    property: property.clone(),
                    range: target.clone(),
                    annotations: Default::default(),
                }
            });
        }
        let class = self.expression(target.clone(), 1, &mut Vec::new()).await?;
        Ok(if matches!(kind, PropertyKind::Data) {
            Axiom::DataPropertyDomain {
                property: property.clone(),
                domain: class,
                annotations: Default::default(),
            }
        } else {
            object_property_schema(
                ObjectPropertyExpression::named(property.clone()),
                class,
                is_domain,
            )
        })
    }
}

pub(super) fn object_property_schema(
    property: ObjectPropertyExpression,
    class: ClassExpression,
    is_domain: bool,
) -> Axiom {
    if is_domain {
        Axiom::ObjectPropertyDomain {
            property,
            domain: class,
            annotations: Default::default(),
        }
    } else {
        Axiom::ObjectPropertyRange {
            property,
            range: class,
            annotations: Default::default(),
        }
    }
}
