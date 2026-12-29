//! The statements of one class expression or data range, up to the operand
//! that nests. Nothing here recurses. The futures are boxed, because the
//! functions that do recurse would otherwise hold them on the stack.
use owl_structural_model::{ClassExpression, DataRange, FacetRestriction, Individual};
use rdf_structural_model::{Literal, Subject, Term, Triple};

use super::encoder::Encoder;
use super::terms::{OWL, RDF, RDFS, XSD_BOOLEAN, iri};
use super::vocabulary::{is_owl_thing, is_rdfs_literal, term};
use crate::bounded::ReadFuture;
use crate::{ReadError, TripleSink};
use iri_rfc3987::Iri;
use std::convert::Infallible;

/// A class expression or data range whose own statements are written.
pub(super) enum Open<'e> {
    /// It has no nested operand; this term stands for it.
    Complete(Term),
    /// `node` still needs its edge `predicate` to `operand`.
    Lacks {
        node: Subject,
        predicate: &'static str,
        operand: Operand<'e>,
    },
}

/// An operand that may nest.
pub(super) enum Operand<'e> {
    Class(&'e ClassExpression),
    Classes(&'e [ClassExpression]),
    Range(&'e DataRange),
    Ranges(&'e [DataRange]),
}

impl<S: TripleSink> Encoder<'_, S> {
    pub(super) fn open_class<'s, 'e: 's>(
        &'s mut self,
        expression: &'e ClassExpression,
        depth: usize,
    ) -> ReadFuture<'s, Open<'e>, S::Error, Infallible> {
        Box::pin(async move {
            self.budget.node(depth)?;
            let (node, predicate, operand) = match expression {
                ClassExpression::Named(class) => {
                    return Ok(Open::Complete(Term::Iri(class.clone())));
                }
                ClassExpression::ObjectIntersectionOf(operands) => (
                    self.class_descriptor(depth).await?,
                    "intersectionOf",
                    Operand::Classes(operands.as_slice()),
                ),
                ClassExpression::ObjectUnionOf(operands) => (
                    self.class_descriptor(depth).await?,
                    "unionOf",
                    Operand::Classes(operands.as_slice()),
                ),
                ClassExpression::ObjectComplementOf(operand) => (
                    self.class_descriptor(depth).await?,
                    "complementOf",
                    Operand::Class(operand),
                ),
                ClassExpression::ObjectSomeValuesFrom { property, filler } => (
                    self.restriction_node(property, depth).await?,
                    "someValuesFrom",
                    Operand::Class(filler),
                ),
                ClassExpression::ObjectAllValuesFrom { property, filler } => (
                    self.restriction_node(property, depth).await?,
                    "allValuesFrom",
                    Operand::Class(filler),
                ),
                ClassExpression::DataSomeValuesFrom { properties, range } => (
                    self.data_quantifier(properties.as_slice(), depth).await?,
                    "someValuesFrom",
                    Operand::Range(range),
                ),
                ClassExpression::DataAllValuesFrom { properties, range } => (
                    self.data_quantifier(properties.as_slice(), depth).await?,
                    "allValuesFrom",
                    Operand::Range(range),
                ),
                ClassExpression::ObjectMinCardinality {
                    cardinality,
                    property,
                    filler,
                }
                | ClassExpression::ObjectMaxCardinality {
                    cardinality,
                    property,
                    filler,
                }
                | ClassExpression::ObjectExactCardinality {
                    cardinality,
                    property,
                    filler,
                } => {
                    let node = self.restriction_node(property, depth).await?;
                    let qualified = !is_owl_thing(filler);
                    self.cardinality_edge(&node, expression, qualified, cardinality)
                        .await?;
                    if !qualified {
                        return Ok(Open::Complete(term(&node)));
                    }
                    (node, "onClass", Operand::Class(filler))
                }
                ClassExpression::DataMinCardinality {
                    cardinality,
                    property,
                    range,
                }
                | ClassExpression::DataMaxCardinality {
                    cardinality,
                    property,
                    range,
                }
                | ClassExpression::DataExactCardinality {
                    cardinality,
                    property,
                    range,
                } => {
                    let qualified = !is_rdfs_literal(range);
                    let node = self.data_restriction(property, depth).await?;
                    self.cardinality_edge(&node, expression, qualified, cardinality)
                        .await?;
                    if !qualified {
                        return Ok(Open::Complete(term(&node)));
                    }
                    (node, "onDataRange", Operand::Range(range))
                }
                ClassExpression::ObjectOneOf(individuals) => {
                    return self.enumeration(individuals.as_slice(), depth).await;
                }
                ClassExpression::ObjectHasValue {
                    property,
                    individual,
                } => {
                    let node = self.restriction_node(property, depth).await?;
                    self.budget.node(depth + 1)?;
                    let value = crate::assertions::individual_term(individual);
                    return self.completed(node, "hasValue", value).await;
                }
                ClassExpression::DataHasValue { property, value } => {
                    let node = self.data_restriction(property, depth).await?;
                    self.budget.node(depth + 1)?;
                    let value = Term::Literal(value.clone());
                    return self.completed(node, "hasValue", value).await;
                }
                ClassExpression::ObjectHasSelf { property } => {
                    let node = self.restriction_node(property, depth).await?;
                    let boolean = Literal::typed("true", crate::vocabulary(XSD_BOOLEAN))
                        .expect("canonical boolean literal");
                    return self
                        .completed(node, "hasSelf", Term::Literal(boolean))
                        .await;
                }
            };
            Ok(Open::Lacks {
                node,
                predicate,
                operand,
            })
        })
    }

    pub(super) fn open_range<'s, 'e: 's>(
        &'s mut self,
        range: &'e DataRange,
        depth: usize,
    ) -> ReadFuture<'s, Open<'e>, S::Error, Infallible> {
        Box::pin(async move {
            self.budget.check(depth)?;
            if let DataRange::Datatype(datatype) | DataRange::NaryDatatype { datatype, .. } = range
            {
                return Ok(Open::Complete(Term::Iri(datatype.clone())));
            }
            let node = self.blank(depth)?;
            self.edge(&node, RDF, "type", Term::Iri(iri(RDFS, "Datatype")))
                .await?;
            let (predicate, operand) = match range {
                DataRange::Datatype(_) | DataRange::NaryDatatype { .. } => {
                    unreachable!("named ranges return before descriptor allocation")
                }
                DataRange::DataIntersectionOf(members) => {
                    ("intersectionOf", Operand::Ranges(members.as_slice()))
                }
                DataRange::DataUnionOf(members) => ("unionOf", Operand::Ranges(members.as_slice())),
                DataRange::DataComplementOf(inner) => {
                    ("datatypeComplementOf", Operand::Range(inner))
                }
                DataRange::DataOneOf(values) => {
                    let list = self.literal_list(values.as_slice(), depth + 1).await?;
                    return self.completed(node, "oneOf", list).await;
                }
                DataRange::DatatypeRestriction {
                    datatype,
                    restrictions,
                } => {
                    self.edge(&node, OWL, "onDatatype", Term::Iri(datatype.clone()))
                        .await?;
                    let list = self.facet_list(restrictions.as_slice(), depth + 1).await?;
                    return self.completed(node, "withRestrictions", list).await;
                }
            };
            Ok(Open::Lacks {
                node,
                predicate,
                operand,
            })
        })
    }

    /// Write the last edge of a node that nests nothing.
    async fn completed<'e>(
        &mut self,
        node: Subject,
        predicate: &'static str,
        value: Term,
    ) -> Result<Open<'e>, ReadError<S::Error>> {
        self.edge(&node, OWL, predicate, value).await?;
        Ok(Open::Complete(term(&node)))
    }

    async fn enumeration<'e>(
        &mut self,
        individuals: &[Individual],
        depth: usize,
    ) -> Result<Open<'e>, ReadError<S::Error>> {
        let node = self.class_descriptor(depth).await?;
        let mut list = Term::Iri(iri(RDF, "nil"));
        for individual in individuals.iter().rev() {
            let cell = self.blank(depth + 1)?;
            list = self
                .list_cell(&cell, crate::assertions::individual_term(individual), list)
                .await?;
        }
        self.completed(node, "oneOf", list).await
    }

    async fn literal_list(
        &mut self,
        values: &[Literal],
        depth: usize,
    ) -> Result<Term, ReadError<S::Error>> {
        let mut list = Term::Iri(iri(RDF, "nil"));
        for value in values.iter().rev() {
            let cell = self.blank(depth)?;
            list = self
                .list_cell(&cell, Term::Literal(value.clone()), list)
                .await?;
        }
        Ok(list)
    }

    async fn facet_list(
        &mut self,
        restrictions: &[FacetRestriction],
        depth: usize,
    ) -> Result<Term, ReadError<S::Error>> {
        let mut list = Term::Iri(iri(RDF, "nil"));
        for restriction in restrictions.iter().rev() {
            let cell = self.blank(depth)?;
            let facet = self.blank(depth)?;
            self.push(Triple::new(
                facet.clone(),
                restriction.facet().clone(),
                Term::Literal(restriction.value().clone()),
            ))
            .await?;
            list = self.list_cell(&cell, term(&facet), list).await?;
        }
        Ok(list)
    }

    async fn class_descriptor(&mut self, depth: usize) -> Result<Subject, ReadError<S::Error>> {
        let node = self.blank(depth)?;
        self.edge(&node, RDF, "type", Term::Iri(iri(OWL, "Class")))
            .await?;
        Ok(node)
    }

    /// The node of a restriction on one data property.
    async fn data_restriction(
        &mut self,
        property: &Iri<String>,
        depth: usize,
    ) -> Result<Subject, ReadError<S::Error>> {
        let node = self.restriction_subject(depth).await?;
        self.budget.check(depth + 1)?;
        self.edge(&node, OWL, "onProperty", Term::Iri(property.clone()))
            .await?;
        Ok(node)
    }

    /// The node of a quantifier over one or more data properties.
    async fn data_quantifier(
        &mut self,
        properties: &[Iri<String>],
        depth: usize,
    ) -> Result<Subject, ReadError<S::Error>> {
        let node = self.restriction_subject(depth).await?;
        let (predicate, properties) = match properties {
            [property] => ("onProperty", Term::Iri(property.clone())),
            _ => (
                "onProperties",
                self.data_property_list(properties, depth + 1).await?,
            ),
        };
        self.edge(&node, OWL, predicate, properties).await?;
        Ok(node)
    }
}
