//! Class expressions and data ranges, emitted depth-first into the sink.
use owl_structural_model::{ClassExpression, DataRange};
use rdf_structural_model::{Literal, Subject, Term, Triple};

use super::encoder::Encoder;
use super::terms::{OWL, RDF, RDFS, XSD_BOOLEAN, iri};
use super::vocabulary::{is_owl_thing, is_rdfs_literal, term};
use crate::{ReadError, TripleSink};

impl<S: TripleSink> Encoder<'_, S> {
    pub(super) async fn data_range(
        &mut self,
        range: &DataRange,
        depth: usize,
    ) -> Result<Term, ReadError<S::Error>> {
        self.budget.check(depth)?;
        if let DataRange::Datatype(datatype) | DataRange::NaryDatatype { datatype, .. } = range {
            return Ok(Term::Iri(datatype.clone()));
        }
        let node = self.blank(depth)?;
        self.edge(&node, RDF, "type", Term::Iri(iri(RDFS, "Datatype")))
            .await?;
        match range {
            DataRange::Datatype(_) | DataRange::NaryDatatype { .. } => {
                unreachable!("named ranges return before descriptor allocation")
            }
            DataRange::DataIntersectionOf(members) | DataRange::DataUnionOf(members) => {
                let mut list = Term::Iri(iri(RDF, "nil"));
                for member in members.as_slice().iter().rev() {
                    let cell = self.blank(depth + 1)?;
                    let item = Box::pin(self.data_range(member, depth + 1)).await?;
                    list = self.list_cell(&cell, item, list).await?;
                }
                let predicate = if matches!(range, DataRange::DataIntersectionOf(_)) {
                    "intersectionOf"
                } else {
                    "unionOf"
                };
                self.edge(&node, OWL, predicate, list).await?;
            }
            DataRange::DataComplementOf(inner) => {
                let inner = Box::pin(self.data_range(inner, depth + 1)).await?;
                self.edge(&node, OWL, "datatypeComplementOf", inner).await?;
            }
            DataRange::DataOneOf(values) => {
                let mut list = Term::Iri(iri(RDF, "nil"));
                for value in values.as_slice().iter().rev() {
                    let cell = self.blank(depth + 1)?;
                    list = self
                        .list_cell(&cell, Term::Literal(value.clone()), list)
                        .await?;
                }
                self.edge(&node, OWL, "oneOf", list).await?;
            }
            DataRange::DatatypeRestriction {
                datatype,
                restrictions,
            } => {
                self.edge(&node, OWL, "onDatatype", Term::Iri(datatype.clone()))
                    .await?;
                let mut list = Term::Iri(iri(RDF, "nil"));
                for restriction in restrictions.as_slice().iter().rev() {
                    let cell = self.blank(depth + 1)?;
                    let facet = self.blank(depth + 1)?;
                    self.push(Triple::new(
                        facet.clone(),
                        restriction.facet().clone(),
                        Term::Literal(restriction.value().clone()),
                    ))
                    .await?;
                    list = self.list_cell(&cell, term(&facet), list).await?;
                }
                self.edge(&node, OWL, "withRestrictions", list).await?;
            }
        }
        Ok(term(&node))
    }
    pub(super) async fn class_descriptor(
        &mut self,
        depth: usize,
    ) -> Result<Subject, ReadError<S::Error>> {
        let node = self.blank(depth)?;
        self.edge(&node, RDF, "type", Term::Iri(iri(OWL, "Class")))
            .await?;
        Ok(node)
    }

    pub(super) async fn class_list(
        &mut self,
        classes: &[ClassExpression],
        depth: usize,
    ) -> Result<Term, ReadError<S::Error>> {
        let mut list = Term::Iri(iri(RDF, "nil"));
        for class in classes.iter().rev() {
            let cell = self.blank(depth)?;
            let member = Box::pin(self.expression(class, depth)).await?;
            list = self.list_cell(&cell, member, list).await?;
        }
        Ok(list)
    }

    pub(super) async fn expression(
        &mut self,
        e: &ClassExpression,
        depth: usize,
    ) -> Result<Term, ReadError<S::Error>> {
        self.budget.node(depth)?;
        match e {
            ClassExpression::Named(v) => Ok(Term::Iri(v.clone())),
            ClassExpression::ObjectIntersectionOf(operands)
            | ClassExpression::ObjectUnionOf(operands) => {
                let node = self.class_descriptor(depth).await?;
                let list = self.class_list(operands.as_slice(), depth + 1).await?;
                let predicate = if matches!(e, ClassExpression::ObjectIntersectionOf(_)) {
                    "intersectionOf"
                } else {
                    "unionOf"
                };
                self.edge(&node, OWL, predicate, list).await?;
                Ok(term(&node))
            }
            ClassExpression::ObjectComplementOf(operand) => {
                let node = self.class_descriptor(depth).await?;
                let inner = Box::pin(self.expression(operand, depth + 1)).await?;
                self.edge(&node, OWL, "complementOf", inner).await?;
                Ok(term(&node))
            }
            ClassExpression::ObjectOneOf(individuals) => {
                let node = self.class_descriptor(depth).await?;
                let mut list = Term::Iri(iri(RDF, "nil"));
                for individual in individuals.as_slice().iter().rev() {
                    let cell = self.blank(depth + 1)?;
                    list = self
                        .list_cell(&cell, crate::assertions::individual_term(individual), list)
                        .await?;
                }
                self.edge(&node, OWL, "oneOf", list).await?;
                Ok(term(&node))
            }
            ClassExpression::ObjectSomeValuesFrom { property, filler }
            | ClassExpression::ObjectAllValuesFrom { property, filler } => {
                let node = self.restriction_node(property, depth).await?;
                let filler = Box::pin(self.expression(filler, depth + 1)).await?;
                self.edge(
                    &node,
                    OWL,
                    if matches!(e, ClassExpression::ObjectSomeValuesFrom { .. }) {
                        "someValuesFrom"
                    } else {
                        "allValuesFrom"
                    },
                    filler,
                )
                .await?;
                Ok(term(&node))
            }
            ClassExpression::ObjectHasValue {
                property,
                individual,
            } => {
                let node = self.restriction_node(property, depth).await?;
                self.budget.node(depth + 1)?;
                self.edge(
                    &node,
                    OWL,
                    "hasValue",
                    crate::assertions::individual_term(individual),
                )
                .await?;
                Ok(term(&node))
            }
            ClassExpression::DataSomeValuesFrom { properties, range }
            | ClassExpression::DataAllValuesFrom { properties, range } => {
                let node = self.restriction_subject(depth).await?;
                if let [property] = properties.as_slice() {
                    self.edge(&node, OWL, "onProperty", Term::Iri(property.clone()))
                        .await?;
                } else {
                    let list = self
                        .data_property_list(properties.as_slice(), depth + 1)
                        .await?;
                    self.edge(&node, OWL, "onProperties", list).await?;
                }
                let predicate = if matches!(e, ClassExpression::DataSomeValuesFrom { .. }) {
                    "someValuesFrom"
                } else {
                    "allValuesFrom"
                };
                let range = Box::pin(self.data_range(range, depth + 1)).await?;
                self.edge(&node, OWL, predicate, range).await?;
                Ok(term(&node))
            }
            ClassExpression::DataHasValue { property, value } => {
                let node = self.restriction_subject(depth).await?;
                self.budget.check(depth + 1)?;
                self.edge(&node, OWL, "onProperty", Term::Iri(property.clone()))
                    .await?;
                self.budget.node(depth + 1)?;
                self.edge(&node, OWL, "hasValue", Term::Literal(value.clone()))
                    .await?;
                Ok(term(&node))
            }
            ClassExpression::ObjectHasSelf { property } => {
                let node = self.restriction_node(property, depth).await?;
                let boolean = Literal::typed("true", crate::vocabulary(XSD_BOOLEAN))
                    .expect("canonical boolean literal");
                self.edge(&node, OWL, "hasSelf", Term::Literal(boolean))
                    .await?;
                Ok(term(&node))
            }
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
                self.cardinality_edge(&node, e, qualified, cardinality)
                    .await?;
                if qualified {
                    let class = Box::pin(self.expression(filler, depth + 1)).await?;
                    self.edge(&node, OWL, "onClass", class).await?;
                }
                Ok(term(&node))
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
                let node = self.restriction_subject(depth).await?;
                self.budget.check(depth + 1)?;
                self.edge(&node, OWL, "onProperty", Term::Iri(property.clone()))
                    .await?;
                let qualified = !is_rdfs_literal(range);
                self.cardinality_edge(&node, e, qualified, cardinality)
                    .await?;
                if qualified {
                    let filler = Box::pin(self.data_range(range, depth + 1)).await?;
                    self.edge(&node, OWL, "onDataRange", filler).await?;
                }
                Ok(term(&node))
            }
        }
    }
}
