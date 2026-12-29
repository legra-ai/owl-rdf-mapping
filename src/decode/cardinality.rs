//! Cardinality restrictions (Mapping Tables 13 and 15).
use super::class_shape::{Around, Bound, ClassShape};
use super::data_range_arity::UNARY_DATA_RANGE;
use super::restriction::{RestrictedProperty, Restriction};
use super::{Decoder, nonnegative_integer, optional};
use crate::DeclarationLookup;
use crate::assertions::PropertyKind;
use crate::encode::{OWL, RDFS, iri};
use crate::{ExpectedProperty, MappingError, RdfRead, ReadError, Row};
use iri_rfc3987::Iri;
use owl_structural_model::{
    Cardinality, ClassExpression, ObjectPropertyExpression, UnaryDataRange,
};
use rdf_structural_model::Term;

/// The cardinality a restriction states.
#[derive(Debug, Clone, Copy)]
pub(super) struct CardinalityBound<'r> {
    bound: Bound,
    qualified: bool,
    number: &'r Term,
}

impl CardinalityBound<'_> {
    const PREDICATES: [(&'static str, Bound, bool); 6] = [
        ("minCardinality", Bound::Min, false),
        ("maxCardinality", Bound::Max, false),
        ("cardinality", Bound::Exact, false),
        ("minQualifiedCardinality", Bound::Min, true),
        ("maxQualifiedCardinality", Bound::Max, true),
        ("qualifiedCardinality", Bound::Exact, true),
    ];

    fn over_data(
        self,
        cardinality: Cardinality,
        property: Iri<String>,
        range: UnaryDataRange,
    ) -> ClassExpression {
        match self.bound {
            Bound::Min => ClassExpression::DataMinCardinality {
                cardinality,
                property,
                range,
            },
            Bound::Max => ClassExpression::DataMaxCardinality {
                cardinality,
                property,
                range,
            },
            Bound::Exact => ClassExpression::DataExactCardinality {
                cardinality,
                property,
                range,
            },
        }
    }
}

impl<'r> Restriction<'r> {
    /// The cardinality among `rows`, if there is one.
    pub(super) fn cardinality(
        &self,
        rows: &'r [Row<'_>],
    ) -> Result<Option<CardinalityBound<'r>>, MappingError> {
        let mut found = None;
        for (predicate, bound, qualified) in CardinalityBound::PREDICATES {
            if let Some(number) = optional(rows, OWL, predicate)?
                && found
                    .replace(CardinalityBound {
                        bound,
                        qualified,
                        number,
                    })
                    .is_some()
            {
                return Err(MappingError::Malformed(
                    "exactly one cardinality operator required",
                ));
            }
        }
        if let Some(CardinalityBound { qualified, .. }) = found
            && (self.properties.is_some()
                || self.some.is_some()
                || self.all.is_some()
                || self.value.is_some()
                || self.has_self.is_some()
                || (self.on_class.is_some() && self.on_data_range.is_some())
                || qualified != (self.on_class.is_some() || self.on_data_range.is_some()))
        {
            return Err(MappingError::Malformed("conflicting cardinality fields"));
        }
        Ok(found)
    }
}

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    pub(super) async fn cardinality_shape(
        &mut self,
        restriction: &Restriction<'_>,
        bound: CardinalityBound<'_>,
        depth: usize,
    ) -> Result<ClassShape, ReadError<R::Error, D::Error>> {
        restriction.on_property()?;
        let cardinality = nonnegative_integer(bound.number)?;
        match self.counted_property(restriction, depth).await? {
            RestrictedProperty::Data(property) => {
                let range = self.counted_range(restriction.on_data_range, depth).await?;
                Ok(ClassShape::Complete(bound.over_data(
                    cardinality,
                    property,
                    range,
                )))
            }
            RestrictedProperty::Object(property) => {
                let around = Around::Cardinality {
                    bound: bound.bound,
                    cardinality,
                    property,
                };
                Ok(match restriction.on_class {
                    Some(class) => ClassShape::Around {
                        around,
                        operand: class.clone(),
                    },
                    None => ClassShape::Complete(
                        around.class(ClassExpression::named(iri(OWL, "Thing"))),
                    ),
                })
            }
        }
    }

    async fn counted_property(
        &mut self,
        restriction: &Restriction<'_>,
        depth: usize,
    ) -> Result<RestrictedProperty, ReadError<R::Error, D::Error>> {
        let property = restriction.on_property()?;
        let (on_class, on_data_range) = (
            restriction.on_class.is_some(),
            restriction.on_data_range.is_some(),
        );
        let Term::Iri(name) = property else {
            if on_data_range {
                return Err(
                    MappingError::Malformed("data cardinality property must be IRI").into(),
                );
            }
            let property = self.property(property, depth + 1).await?;
            return Ok(RestrictedProperty::Object(property));
        };
        self.budget.node(depth + 1)?;
        let expected = match (on_class, on_data_range) {
            (true, _) => ExpectedProperty::Object,
            (false, true) => ExpectedProperty::Data,
            (false, false) => ExpectedProperty::ObjectOrData,
        };
        match self.property_kind(name, expected).await? {
            PropertyKind::Data if !on_class => Ok(RestrictedProperty::Data(name.clone())),
            PropertyKind::Object if !on_data_range => Ok(RestrictedProperty::Object(
                ObjectPropertyExpression::named(name.clone()),
            )),
            _ => Err(MappingError::property_typing(expected, name).into()),
        }
    }

    /// The range whose values are counted; every literal if none is stated.
    async fn counted_range(
        &mut self,
        range: Option<&Term>,
        depth: usize,
    ) -> Result<UnaryDataRange, ReadError<R::Error, D::Error>> {
        let Some(range) = range else {
            return Ok(UnaryDataRange::datatype(iri(RDFS, "Literal")));
        };
        let range = self.data_range(range, depth + 1, &mut Vec::new()).await?;
        UnaryDataRange::try_new(range).map_err(|_| MappingError::Malformed(UNARY_DATA_RANGE).into())
    }
}
