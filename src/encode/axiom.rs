//! Root dispatch for one supported axiom and the public streaming entry point.
use iri_rfc3987::Iri;
use owl_structural_model::{
    AnnotationSubject, Axiom, ObjectPropertyExpression, SubObjectPropertyExpression,
};
use rdf_structural_model::{Subject, Term, Triple};

use super::encoder::Encoder;
use super::relation::RelationOperands;
use super::terms::{OWL, RDF, RDFS, iri};
use super::vocabulary::{annotation_term, subject};
use crate::bounded::Budget;
use crate::{CancellationToken, Limits, MappingError, ReadError, TripleSink, map_named_axiom};

/// Translate one supported axiom using a fresh caller-owned blank-node scope,
/// streaming every RDF triple into `sink` as soon as it is formed.
///
/// The scope MUST be unique for this invocation relative to the destination graph
/// and anonymous individuals. The whole axiom is validated against `limits`
/// before the first triple is emitted; each triple is then charged to the budget
/// and awaited into the sink, which provides back-pressure. Nothing is retained
/// by the mapper. Destination failure or cancellation can leave an emitted
/// prefix; transactionality belongs to the sink. Successful return yields the
/// axiom's main triple, emitted after its operands and before its annotations.
/// RDF graph semantics erase duplicate annotation occurrences; lists preserve
/// property order and repetitions. This is not an ontology parser,
/// type-inference engine or full OWL RDF mapping.
pub async fn emit_axiom<S: TripleSink>(
    axiom: &Axiom,
    scope: Iri<String>,
    limits: &Limits,
    cancellation: &CancellationToken,
    sink: &mut S,
) -> Result<Triple, ReadError<S::Error>> {
    crate::preflight::validate(axiom, &scope, limits, cancellation)?;
    if scope.as_str().len() > limits.max_term_bytes {
        return Err(MappingError::Limit("term bytes").into());
    }
    let mut encoder = Encoder {
        budget: Budget::new(limits, cancellation)?,
        scope,
        next: 0,
        sink,
    };
    encoder.axiom(axiom).await
}

impl<S: TripleSink> Encoder<'_, S> {
    async fn axiom(&mut self, axiom: &Axiom) -> Result<Triple, ReadError<S::Error>> {
        let root = match axiom {
            Axiom::SubClassOf {
                sub_class,
                super_class,
                ..
            } => {
                let sub = Box::pin(self.expression(sub_class, 1)).await?;
                let sup = Box::pin(self.expression(super_class, 1)).await?;
                Triple::new(subject(&sub)?, iri(RDFS, "subClassOf"), sup)
            }
            Axiom::DisjointClasses { classes, .. } => match classes.as_slice() {
                [left, right] => {
                    let left = Box::pin(self.expression(left, 1)).await?;
                    let right = Box::pin(self.expression(right, 1)).await?;
                    Triple::new(subject(&left)?, iri(OWL, "disjointWith"), right)
                }
                operands => {
                    let node = self.blank(1)?;
                    let list = self.class_list(operands, 2).await?;
                    self.edge(&node, OWL, "members", list).await?;
                    Triple::new(
                        node,
                        iri(RDF, "type"),
                        Term::Iri(iri(OWL, "AllDisjointClasses")),
                    )
                }
            },
            Axiom::DisjointUnion { class, classes, .. } => Triple::new(
                Subject::Iri(class.clone()),
                iri(OWL, "disjointUnionOf"),
                self.class_list(classes.as_slice(), 1).await?,
            ),
            Axiom::ObjectPropertyDomain {
                property,
                domain: class,
                ..
            }
            | Axiom::ObjectPropertyRange {
                property,
                range: class,
                ..
            } => {
                let local = if matches!(axiom, Axiom::ObjectPropertyDomain { .. }) {
                    "domain"
                } else {
                    "range"
                };
                let property = self.property(property, 1).await?;
                let class = Box::pin(self.expression(class, 1)).await?;
                Triple::new(subject(&property)?, iri(RDFS, local), class)
            }
            Axiom::DataPropertyDomain {
                property, domain, ..
            } => Triple::new(
                Subject::Iri(property.clone()),
                iri(RDFS, "domain"),
                Box::pin(self.expression(domain, 1)).await?,
            ),
            Axiom::DatatypeDefinition {
                datatype, range, ..
            } => Triple::new(
                Subject::Iri(datatype.clone()),
                iri(OWL, "equivalentClass"),
                Box::pin(self.data_range(range, 1)).await?,
            ),
            Axiom::DataPropertyRange {
                property, range, ..
            } => Triple::new(
                Subject::Iri(property.clone()),
                iri(RDFS, "range"),
                Box::pin(self.data_range(range, 1)).await?,
            ),
            Axiom::AnnotationPropertyDomain {
                property,
                domain: target,
                ..
            }
            | Axiom::AnnotationPropertyRange {
                property,
                range: target,
                ..
            } => {
                let predicate = if matches!(axiom, Axiom::AnnotationPropertyDomain { .. }) {
                    "domain"
                } else {
                    "range"
                };
                Triple::new(
                    Subject::Iri(property.clone()),
                    iri(RDFS, predicate),
                    Term::Iri(target.clone()),
                )
            }
            Axiom::HasKey {
                class, properties, ..
            } => {
                let class = Box::pin(self.expression(class, 1)).await?;
                let properties = self.key(properties).await?;
                Triple::new(subject(&class)?, iri(OWL, "hasKey"), properties)
            }
            Axiom::ClassAssertion {
                class, individual, ..
            } => {
                let class = Box::pin(self.expression(class, 1)).await?;
                Triple::new(
                    crate::assertions::individual_subject(individual),
                    iri(RDF, "type"),
                    class,
                )
            }
            Axiom::ObjectPropertyAssertion {
                property,
                source,
                target,
                ..
            } => {
                let (source, property, target) = match property {
                    ObjectPropertyExpression::Named(v) => (source, v, target),
                    ObjectPropertyExpression::InverseOf(v) => (target, v, source),
                };
                Triple::new(
                    crate::assertions::individual_subject(source),
                    property.clone(),
                    crate::assertions::individual_term(target),
                )
            }
            Axiom::DataPropertyAssertion {
                property,
                source,
                value: target,
                ..
            } => Triple::new(
                crate::assertions::individual_subject(source),
                property.clone(),
                Term::Literal(target.clone()),
            ),
            Axiom::NegativeObjectPropertyAssertion {
                property,
                source,
                target,
                ..
            } => {
                let property = self.property(property, 2).await?;
                self.negative_assertion(
                    source,
                    property,
                    "targetIndividual",
                    crate::assertions::individual_term(target),
                )
                .await?
            }
            Axiom::NegativeDataPropertyAssertion {
                property,
                source,
                value,
                ..
            } => {
                self.negative_assertion(
                    source,
                    Term::Iri(property.clone()),
                    "targetValue",
                    Term::Literal(value.clone()),
                )
                .await?
            }
            Axiom::AnnotationAssertion {
                property,
                subject,
                value,
                ..
            } => Triple::new(
                match subject {
                    AnnotationSubject::Iri(v) => Subject::Iri(v.clone()),
                    AnnotationSubject::AnonymousIndividual(v) => Subject::BlankNode(v.clone()),
                },
                property.clone(),
                annotation_term(value),
            ),
            Axiom::SubObjectPropertyOf {
                sub_property: SubObjectPropertyExpression::Property(sub_property),
                super_property,
                ..
            } => {
                let sub = self.property(sub_property, 1).await?;
                let sup = self.property(super_property, 1).await?;
                Triple::new(subject(&sub)?, iri(RDFS, "subPropertyOf"), sup)
            }
            Axiom::SubDataPropertyOf {
                sub_property,
                super_property,
                ..
            }
            | Axiom::SubAnnotationPropertyOf {
                sub_property,
                super_property,
                ..
            } => Triple::new(
                Subject::Iri(sub_property.clone()),
                iri(RDFS, "subPropertyOf"),
                Term::Iri(super_property.clone()),
            ),
            Axiom::SubObjectPropertyOf {
                sub_property: SubObjectPropertyExpression::Chain(chain),
                super_property,
                ..
            } => {
                let sup = self.property(super_property, 1).await?;
                let list = self.chain(chain.as_slice()).await?;
                Triple::new(subject(&sup)?, iri(OWL, "propertyChainAxiom"), list)
            }
            Axiom::EquivalentClasses {
                classes,
                annotations,
            } => {
                let operands = RelationOperands::Classes(classes.as_slice());
                self.pairwise(operands, "equivalentClass", annotations.as_slice())
                    .await?
            }
            Axiom::SameIndividual {
                individuals,
                annotations,
            } => {
                let operands = RelationOperands::Individuals(individuals.as_slice());
                self.pairwise(operands, "sameAs", annotations.as_slice())
                    .await?
            }
            Axiom::DifferentIndividuals { individuals, .. } => {
                let operands = RelationOperands::Individuals(individuals.as_slice());
                if individuals.as_slice().len() == 2 {
                    self.pairwise(operands, "differentFrom", &[]).await?
                } else {
                    self.members(operands, "AllDifferent").await?
                }
            }
            Axiom::InverseObjectProperties {
                properties,
                annotations,
            } => {
                let operands = RelationOperands::ObjectProperties(properties.as_slice());
                self.pairwise(operands, "inverseOf", annotations.as_slice())
                    .await?
            }
            Axiom::EquivalentObjectProperties {
                properties,
                annotations,
            } => {
                let operands = RelationOperands::ObjectProperties(properties.as_slice());
                self.pairwise(operands, "equivalentProperty", annotations.as_slice())
                    .await?
            }
            Axiom::EquivalentDataProperties {
                properties,
                annotations,
            } => {
                let operands = RelationOperands::DataProperties(properties.as_slice());
                self.pairwise(operands, "equivalentProperty", annotations.as_slice())
                    .await?
            }
            Axiom::DisjointObjectProperties { properties, .. } => {
                let operands = RelationOperands::ObjectProperties(properties.as_slice());
                self.disjoint_properties(operands).await?
            }
            Axiom::DisjointDataProperties { properties, .. } => {
                let operands = RelationOperands::DataProperties(properties.as_slice());
                self.disjoint_properties(operands).await?
            }
            Axiom::Declaration { entity, .. } => {
                map_named_axiom(
                    &Axiom::<owl_structural_model::OwlLiteral>::declaration(entity.clone()),
                    (),
                )
                .map_err(|_| MappingError::Unsupported("declaration"))?
                .triple
            }
            _ => {
                let (property, class) = crate::characteristic(axiom).ok_or(
                    MappingError::Unsupported("axiom outside supported mapping slice"),
                )?;
                let property = match property {
                    crate::CharacteristicProperty::Object(property) => {
                        subject(&self.property(property, 1).await?)?
                    }
                    crate::CharacteristicProperty::Data(property) => Subject::Iri(property.clone()),
                };
                crate::characteristic_triple(property, class)
            }
        };
        self.push(root.clone()).await?;
        if !axiom.annotations().is_empty() {
            let node = if matches!(
                axiom,
                Axiom::NegativeObjectPropertyAssertion { .. }
                    | Axiom::NegativeDataPropertyAssertion { .. }
            ) || matches!(axiom, Axiom::DisjointClasses { classes, .. } if classes.as_slice().len() > 2)
                || matches!(axiom, Axiom::DifferentIndividuals { individuals, .. } if individuals.as_slice().len() > 2)
                || matches!(axiom, Axiom::DisjointObjectProperties { properties, .. } if properties.as_slice().len() > 2)
                || matches!(axiom, Axiom::DisjointDataProperties { properties, .. } if properties.as_slice().len() > 2)
            {
                root.subject().clone()
            } else {
                self.reify(&root, "Axiom", 1).await?
            };
            Box::pin(self.annotations(&node, axiom.annotations().as_slice(), 1)).await?;
        }
        Ok(root)
    }
}
