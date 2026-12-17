//! Recursive class expressions: constructors and restrictions.
use super::{Decoder, allowed, nonnegative_integer, one, optional};
use crate::DeclarationLookup;
use crate::encode::name;
use crate::encode::{OWL, RDF, RDFS, XSD_BOOLEAN, iri, subject};
use crate::{MappingError, RdfRead, ReadError};
use owl_structural_model::{ClassExpression, DataRange, ObjectPropertyExpression, VocabularyTerm};
use rdf_structural_model::{Subject, Term, Triple};

impl<R: RdfRead, D: DeclarationLookup<R::Error>> Decoder<'_, R, D> {
    pub(super) async fn class_constructor(
        &mut self,
        rows: &[Triple],
        depth: usize,
        path: &mut Vec<Subject>,
    ) -> Result<ClassExpression, ReadError<R::Error>> {
        allowed(
            rows,
            &[
                (RDF, "type"),
                (OWL, "intersectionOf"),
                (OWL, "unionOf"),
                (OWL, "complementOf"),
                (OWL, "oneOf"),
            ],
        )?;
        let intersection = optional(rows, OWL, "intersectionOf")?;
        let union = optional(rows, OWL, "unionOf")?;
        let complement = optional(rows, OWL, "complementOf")?;
        let enumeration = optional(rows, OWL, "oneOf")?;
        match (intersection, union, complement, enumeration) {
            (Some(list), None, None, None) | (None, Some(list), None, None) => {
                let mut members = self.class_list(list, depth + 1, path).await?;
                let (build, empty): (fn(_) -> _, _) = if intersection.is_some() {
                    (ClassExpression::object_intersection_of, "Thing")
                } else {
                    (ClassExpression::object_union_of, "Nothing")
                };
                // Table 15 (OWL 1 DL compatibility): an empty intersection is
                // owl:Thing, an empty union owl:Nothing, and a one-element
                // list is its operand.
                match members.len() {
                    0 => Ok(ClassExpression::named(iri(OWL, empty))),
                    1 => Ok(members.remove(0)),
                    _ => build(members).map_err(|_| {
                        MappingError::Malformed("class list requires at least two operands").into()
                    }),
                }
            }
            (None, None, Some(inner), None) => Ok(ClassExpression::object_complement_of(
                self.expression(inner.clone(), depth + 1, path).await?,
            )),
            (None, None, None, Some(list)) => {
                let mut tail = list.clone();
                // bounded: each list cell and its member are charged to the node budget.
                let mut visited = Vec::new();
                let mut members = Vec::new();
                while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
                    self.budget.node(depth + 1)?;
                    members.push(crate::assertions::individual(&member)?);
                }
                if members.is_empty() {
                    // Table 15 (OWL 1 DL compatibility): an empty enumeration is owl:Nothing.
                    return Ok(ClassExpression::named(iri(OWL, "Nothing")));
                }
                ClassExpression::object_one_of(members).map_err(|_| {
                    MappingError::Malformed("object enumeration requires at least one individual")
                        .into()
                })
            }
            _ => Err(MappingError::Malformed("exactly one class constructor required").into()),
        }
    }

    pub(crate) fn expression<'a>(
        &'a mut self,
        value: Term,
        depth: usize,
        path: &'a mut Vec<Subject>,
    ) -> crate::bounded::ReadFuture<'a, ClassExpression, R::Error> {
        Box::pin(async move {
            self.budget.node(depth)?;
            if let Term::Iri(v) = value {
                if v == iri(RDFS, "Literal")
                    || owl_structural_model::OwlDatatype::from_iri(&v).is_some()
                    || self.has_type(&v, iri(RDFS, "Datatype")).await?
                {
                    return Err(MappingError::Malformed("datatype used as class expression").into());
                }
                return Ok(ClassExpression::named(v));
            }
            let node = subject(&value)?;
            if path.contains(&node) {
                return Err(MappingError::Cycle.into());
            }
            // bounded: the class expression recursion path holds one node per nesting level;
            // `budget.node(depth)` refuses depth beyond `max_depth`, and each node
            // is charged to `max_nodes`.
            path.push(node.clone());
            let rows = self.outgoing(&node).await?;
            if one(&rows, RDF, "type")? == name(RDFS, "Datatype") {
                return Err(MappingError::Malformed("datatype used as class expression").into());
            }
            if one(&rows, RDF, "type")? == name(OWL, "Class") {
                let expression = self.class_constructor(&rows, depth, path).await?;
                path.pop();
                return Ok(expression);
            }
            allowed(
                &rows,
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
            if one(&rows, RDF, "type")? != name(OWL, "Restriction") {
                return Err(MappingError::Malformed("restriction type required").into());
            }
            let property = optional(&rows, OWL, "onProperty")?;
            let properties = optional(&rows, OWL, "onProperties")?;
            let some = optional(&rows, OWL, "someValuesFrom")?;
            let all = optional(&rows, OWL, "allValuesFrom")?;
            let value = optional(&rows, OWL, "hasValue")?;
            let has_self = optional(&rows, OWL, "hasSelf")?;
            let on_class = optional(&rows, OWL, "onClass")?;
            let on_data_range = optional(&rows, OWL, "onDataRange")?;
            let mut cardinality = None;
            for (index, predicate) in [
                "minCardinality",
                "maxCardinality",
                "cardinality",
                "minQualifiedCardinality",
                "maxQualifiedCardinality",
                "qualifiedCardinality",
            ]
            .into_iter()
            .enumerate()
            {
                if let Some(number) = optional(&rows, OWL, predicate)?
                    && cardinality.replace((index, number)).is_some()
                {
                    return Err(MappingError::Malformed(
                        "exactly one cardinality operator required",
                    )
                    .into());
                }
            }
            if let Some((index, number)) = cardinality {
                if properties.is_some()
                    || some.is_some()
                    || all.is_some()
                    || value.is_some()
                    || has_self.is_some()
                    || (on_class.is_some() && on_data_range.is_some())
                    || (index >= 3) != (on_class.is_some() || on_data_range.is_some())
                {
                    return Err(MappingError::Malformed("conflicting cardinality fields").into());
                }
                let property =
                    property.ok_or(MappingError::Malformed("required mapping triple missing"))?;
                let cardinality = nonnegative_integer(number)?;
                let property = if let Term::Iri(name) = property {
                    use crate::assertions::PropertyKind;
                    self.budget.node(depth + 1)?;
                    match self.property_kind(name).await? {
                        PropertyKind::Data if on_class.is_none() => {
                            let range = match on_data_range {
                                Some(range) => self.data_range(range, depth + 1, path).await?,
                                None => DataRange::datatype(iri(RDFS, "Literal")),
                            };
                            let property = name.clone();
                            path.pop();
                            return Ok(match index % 3 {
                                0 => ClassExpression::DataMinCardinality {
                                    cardinality,
                                    property,
                                    range,
                                },
                                1 => ClassExpression::DataMaxCardinality {
                                    cardinality,
                                    property,
                                    range,
                                },
                                _ => ClassExpression::DataExactCardinality {
                                    cardinality,
                                    property,
                                    range,
                                },
                            });
                        }
                        PropertyKind::Object if on_data_range.is_none() => {
                            ObjectPropertyExpression::named(name.clone())
                        }
                        _ => return Err(MappingError::PropertyTyping(name.to_string()).into()),
                    }
                } else {
                    if on_data_range.is_some() {
                        return Err(MappingError::Malformed(
                            "data cardinality property must be IRI",
                        )
                        .into());
                    }
                    self.property(property, depth + 1).await?
                };
                let filler = Box::new(match on_class {
                    Some(class) => self.expression(class.clone(), depth + 1, path).await?,
                    None => ClassExpression::named(iri(OWL, "Thing")),
                });
                path.pop();
                return Ok(match index % 3 {
                    0 => ClassExpression::ObjectMinCardinality {
                        cardinality,
                        property,
                        filler,
                    },
                    1 => ClassExpression::ObjectMaxCardinality {
                        cardinality,
                        property,
                        filler,
                    },
                    _ => ClassExpression::ObjectExactCardinality {
                        cardinality,
                        property,
                        filler,
                    },
                });
            }
            if on_class.is_some() || on_data_range.is_some() {
                return Err(MappingError::Malformed(
                    "onClass or onDataRange requires qualified cardinality",
                )
                .into());
            }
            let quantifier = match (some, all, value, has_self) {
                (Some(filler), None, None, None) => Some((filler, true)),
                (None, Some(filler), None, None) => Some((filler, false)),
                _ => None,
            };
            if let Some(list) = properties {
                let Some((filler, existential)) = quantifier.filter(|_| property.is_none()) else {
                    return Err(MappingError::Malformed(
                        "onProperties requires a single data quantifier and no onProperty",
                    )
                    .into());
                };
                let members = self.data_properties(list, depth + 1).await?;
                let expression = self
                    .data_quantifier(members, filler, existential, depth + 1)
                    .await?;
                path.pop();
                return Ok(expression);
            }
            let property =
                property.ok_or(MappingError::Malformed("required mapping triple missing"))?;
            let typed_property =
                if let (Some((filler, existential)), Term::Iri(name)) = (quantifier, property) {
                    self.budget.node(depth + 1)?;
                    match self.property_kind(name).await? {
                        crate::assertions::PropertyKind::Data => {
                            let expression = self
                                .data_quantifier(vec![name.clone()], filler, existential, depth + 1)
                                .await?;
                            path.pop();
                            return Ok(expression);
                        }
                        crate::assertions::PropertyKind::Object => {
                            Some(ObjectPropertyExpression::named(name.clone()))
                        }
                        crate::assertions::PropertyKind::Annotation => {
                            return Err(MappingError::PropertyTyping(name.to_string()).into());
                        }
                    }
                } else {
                    None
                };
            if let (None, None, Some(Term::Literal(value)), None) = (some, all, value, has_self) {
                use crate::assertions::PropertyKind;
                self.budget.node(depth + 1)?;
                let Term::Iri(property) = property else {
                    return Err(
                        MappingError::Malformed("data restriction property must be IRI").into(),
                    );
                };
                match self.property_kind(property).await? {
                    PropertyKind::Data => {}
                    PropertyKind::Object => {
                        return Err(MappingError::Malformed("individual resource required").into());
                    }
                    PropertyKind::Annotation => {
                        return Err(MappingError::PropertyTyping(property.to_string()).into());
                    }
                }
                self.budget.node(depth + 1)?;
                crate::preflight::check_literal(value)?;
                path.pop();
                return Ok(ClassExpression::data_has_value(
                    property.clone(),
                    value.clone(),
                ));
            }
            let property = match typed_property {
                Some(property) => property,
                None => self.property(property, depth + 1).await?,
            };
            let expression = match (some, all, value, has_self) {
                (Some(v), None, None, None) => ClassExpression::object_some_values_from(
                    property,
                    self.expression(v.clone(), depth + 1, path).await?,
                ),
                (None, Some(v), None, None) => ClassExpression::object_all_values_from(
                    property,
                    self.expression(v.clone(), depth + 1, path).await?,
                ),
                (None, None, Some(value), None) => {
                    self.budget.node(depth + 1)?;
                    ClassExpression::object_has_value(
                        property,
                        crate::assertions::individual(value)?,
                    )
                }
                (None, None, None, Some(value)) => {
                    if !matches!(value, Term::Literal(literal)
                        if literal.lexical() == "true" && literal.metadata().datatype().as_str() == XSD_BOOLEAN)
                    {
                        return Err(MappingError::Malformed(
                            "canonical owl:hasSelf true literal required",
                        )
                        .into());
                    }
                    ClassExpression::object_has_self(property)
                }
                _ => {
                    return Err(MappingError::Malformed(
                        "exactly one restriction operator required",
                    )
                    .into());
                }
            };
            path.pop();
            Ok(expression)
        })
    }
}
