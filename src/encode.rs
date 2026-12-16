//! Bounded forward translation of one supported axiom.
use crate::bounded::Budget;
use crate::{CancellationToken, Limits, MappingError, ReadError, TripleSink, map_named_axiom};
use iri_rfc3987::Iri;
use owl_structural_model::{
    Annotation, AnnotationSubject, AnnotationValue, Axiom, ClassExpression, DataRange, Individual,
    ObjectPropertyExpression, SubObjectPropertyExpression,
};
use rdf_structural_model::{BlankNodeId, Literal, Subject, Term, Triple};

pub(crate) const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub(crate) const OWL: &str = "http://www.w3.org/2002/07/owl#";
pub(crate) const XSD_BOOLEAN: &str = "http://www.w3.org/2001/XMLSchema#boolean";
pub(crate) const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
pub(crate) fn iri(namespace: &str, local: &str) -> Iri<String> {
    Iri::parse_owned(format!("{namespace}{local}")).expect("constant absolute RDF vocabulary")
}
pub(crate) fn term(subject: &Subject) -> Term {
    match subject {
        Subject::Iri(v) => Term::Iri(v.clone()),
        Subject::BlankNode(v) => Term::BlankNode(v.clone()),
        Subject::Extension(v) => match *v {},
    }
}
pub(crate) fn subject(value: &Term) -> Result<Subject, MappingError> {
    Subject::try_from(value.clone()).map_err(|_| MappingError::Malformed("resource required"))
}
/// One bounded axiom translation; `root` is its main triple, also present in `triples`.
#[derive(Debug)]
pub struct MappedAxiom {
    pub root: Triple,
    pub triples: Vec<Triple>,
}
struct Encoder<'a> {
    budget: Budget<'a>,
    scope: Iri<String>,
    next: usize,
    triples: Vec<Triple>,
}
impl Encoder<'_> {
    fn blank(&mut self, depth: usize) -> Result<Subject, MappingError> {
        self.budget.node(depth)?;
        let label = format!("m{}", self.next);
        if self
            .scope
            .as_str()
            .len()
            .checked_add(label.len())
            .ok_or(MappingError::Limit("term bytes"))?
            > self.budget.limits.max_term_bytes
        {
            return Err(MappingError::Limit("term bytes"));
        }
        self.next = self
            .next
            .checked_add(1)
            .ok_or(MappingError::Limit("nodes"))?;
        Ok(Subject::BlankNode(
            BlankNodeId::try_new(self.scope.clone(), label).expect("generated blank label"),
        ))
    }
    fn push(&mut self, triple: Triple) -> Result<(), MappingError> {
        self.budget.triple(&triple)?;
        self.triples.push(triple);
        Ok(())
    }
    fn edge(&mut self, s: &Subject, ns: &str, p: &str, o: Term) -> Result<(), MappingError> {
        self.push(Triple::new(s.clone(), iri(ns, p), o))
    }
    fn property(
        &mut self,
        p: &ObjectPropertyExpression,
        depth: usize,
    ) -> Result<Term, MappingError> {
        self.budget.check(depth)?;
        match p {
            ObjectPropertyExpression::Named(v) => Ok(Term::Iri(v.clone())),
            ObjectPropertyExpression::InverseOf(v) => {
                let node = self.blank(depth)?;
                self.edge(&node, OWL, "inverseOf", Term::Iri(v.clone()))?;
                Ok(term(&node))
            }
        }
    }
    fn negative_assertion(
        &mut self,
        source: &Individual,
        property: Term,
        target_field: &str,
        target: Term,
    ) -> Result<Triple, MappingError> {
        let node = self.blank(1)?;
        self.edge(
            &node,
            OWL,
            "sourceIndividual",
            crate::assertions::individual_term(source),
        )?;
        self.edge(&node, OWL, "assertionProperty", property)?;
        self.edge(&node, OWL, target_field, target)?;
        Ok(Triple::new(
            node,
            iri(RDF, "type"),
            Term::Iri(iri(OWL, "NegativePropertyAssertion")),
        ))
    }

    fn restriction_subject(&mut self, depth: usize) -> Result<Subject, MappingError> {
        let node = self.blank(depth)?;
        self.edge(&node, RDF, "type", Term::Iri(iri(OWL, "Restriction")))?;
        Ok(node)
    }

    fn restriction_node(
        &mut self,
        property: &ObjectPropertyExpression,
        depth: usize,
    ) -> Result<Subject, MappingError> {
        let node = self.restriction_subject(depth)?;
        let property = self.property(property, depth + 1)?;
        self.edge(&node, OWL, "onProperty", property)?;
        Ok(node)
    }

    fn data_range(&mut self, range: &DataRange, depth: usize) -> Result<Term, MappingError> {
        self.budget.check(depth)?;
        if let DataRange::Datatype(datatype) = range {
            return Ok(Term::Iri(datatype.clone()));
        }
        let node = self.blank(depth)?;
        self.edge(&node, RDF, "type", Term::Iri(iri(RDFS, "Datatype")))?;
        match range {
            DataRange::Datatype(_) => {
                unreachable!("named ranges return before descriptor allocation")
            }
            DataRange::DataIntersectionOf(members) | DataRange::DataUnionOf(members) => {
                let mut list = Term::Iri(iri(RDF, "nil"));
                for member in members.as_slice().iter().rev() {
                    let cell = self.blank(depth + 1)?;
                    let item = self.data_range(member, depth + 1)?;
                    list = self.list_cell(&cell, item, list)?;
                }
                let predicate = if matches!(range, DataRange::DataIntersectionOf(_)) {
                    "intersectionOf"
                } else {
                    "unionOf"
                };
                self.edge(&node, OWL, predicate, list)?;
            }
            DataRange::DataComplementOf(inner) => {
                let inner = self.data_range(inner, depth + 1)?;
                self.edge(&node, OWL, "datatypeComplementOf", inner)?;
            }
            DataRange::DataOneOf(values) => {
                let mut list = Term::Iri(iri(RDF, "nil"));
                for value in values.as_slice().iter().rev() {
                    let cell = self.blank(depth + 1)?;
                    list = self.list_cell(&cell, Term::Literal(value.clone()), list)?;
                }
                self.edge(&node, OWL, "oneOf", list)?;
            }
            DataRange::DatatypeRestriction {
                datatype,
                restrictions,
            } => {
                self.edge(&node, OWL, "onDatatype", Term::Iri(datatype.clone()))?;
                let mut list = Term::Iri(iri(RDF, "nil"));
                for restriction in restrictions.as_slice().iter().rev() {
                    let cell = self.blank(depth + 1)?;
                    let facet = self.blank(depth + 1)?;
                    self.push(Triple::new(
                        facet.clone(),
                        restriction.facet().clone(),
                        Term::Literal(restriction.value().clone()),
                    ))?;
                    list = self.list_cell(&cell, term(&facet), list)?;
                }
                self.edge(&node, OWL, "withRestrictions", list)?;
            }
        }
        Ok(term(&node))
    }
    fn class_descriptor(&mut self, depth: usize) -> Result<Subject, MappingError> {
        let node = self.blank(depth)?;
        self.edge(&node, RDF, "type", Term::Iri(iri(OWL, "Class")))?;
        Ok(node)
    }

    fn class_list(
        &mut self,
        classes: &[ClassExpression],
        depth: usize,
    ) -> Result<Term, MappingError> {
        let mut list = Term::Iri(iri(RDF, "nil"));
        for class in classes.iter().rev() {
            let cell = self.blank(depth)?;
            let member = self.expression(class, depth)?;
            list = self.list_cell(&cell, member, list)?;
        }
        Ok(list)
    }

    fn expression(&mut self, e: &ClassExpression, depth: usize) -> Result<Term, MappingError> {
        self.budget.node(depth)?;
        match e {
            ClassExpression::Named(v) => Ok(Term::Iri(v.clone())),
            ClassExpression::ObjectIntersectionOf(operands)
            | ClassExpression::ObjectUnionOf(operands) => {
                let node = self.class_descriptor(depth)?;
                let list = self.class_list(operands.as_slice(), depth + 1)?;
                let predicate = if matches!(e, ClassExpression::ObjectIntersectionOf(_)) {
                    "intersectionOf"
                } else {
                    "unionOf"
                };
                self.edge(&node, OWL, predicate, list)?;
                Ok(term(&node))
            }
            ClassExpression::ObjectComplementOf(operand) => {
                let node = self.class_descriptor(depth)?;
                let inner = self.expression(operand, depth + 1)?;
                self.edge(&node, OWL, "complementOf", inner)?;
                Ok(term(&node))
            }
            ClassExpression::ObjectOneOf(individuals) => {
                let node = self.class_descriptor(depth)?;
                let mut list = Term::Iri(iri(RDF, "nil"));
                for individual in individuals.as_slice().iter().rev() {
                    let cell = self.blank(depth + 1)?;
                    list = self.list_cell(
                        &cell,
                        crate::assertions::individual_term(individual),
                        list,
                    )?;
                }
                self.edge(&node, OWL, "oneOf", list)?;
                Ok(term(&node))
            }
            ClassExpression::ObjectSomeValuesFrom { property, filler }
            | ClassExpression::ObjectAllValuesFrom { property, filler } => {
                let node = self.restriction_node(property, depth)?;
                let filler = self.expression(filler, depth + 1)?;
                self.edge(
                    &node,
                    OWL,
                    if matches!(e, ClassExpression::ObjectSomeValuesFrom { .. }) {
                        "someValuesFrom"
                    } else {
                        "allValuesFrom"
                    },
                    filler,
                )?;
                Ok(term(&node))
            }
            ClassExpression::ObjectHasValue {
                property,
                individual,
            } => {
                let node = self.restriction_node(property, depth)?;
                self.budget.node(depth + 1)?;
                self.edge(
                    &node,
                    OWL,
                    "hasValue",
                    crate::assertions::individual_term(individual),
                )?;
                Ok(term(&node))
            }
            ClassExpression::DataSomeValuesFrom { properties, range }
            | ClassExpression::DataAllValuesFrom { properties, range } => {
                let node = self.restriction_subject(depth)?;
                if let [property] = properties.as_slice() {
                    self.edge(&node, OWL, "onProperty", Term::Iri(property.clone()))?;
                } else {
                    let list = self.data_property_list(properties.as_slice(), depth + 1)?;
                    self.edge(&node, OWL, "onProperties", list)?;
                }
                let predicate = if matches!(e, ClassExpression::DataSomeValuesFrom { .. }) {
                    "someValuesFrom"
                } else {
                    "allValuesFrom"
                };
                let range = self.data_range(range, depth + 1)?;
                self.edge(&node, OWL, predicate, range)?;
                Ok(term(&node))
            }
            ClassExpression::DataHasValue { property, value } => {
                let node = self.restriction_subject(depth)?;
                self.budget.check(depth + 1)?;
                self.edge(&node, OWL, "onProperty", Term::Iri(property.clone()))?;
                self.budget.node(depth + 1)?;
                self.edge(&node, OWL, "hasValue", Term::Literal(value.clone()))?;
                Ok(term(&node))
            }
            ClassExpression::ObjectHasSelf { property } => {
                let node = self.restriction_node(property, depth)?;
                let boolean = Literal::typed("true", crate::vocabulary(XSD_BOOLEAN))
                    .expect("canonical boolean literal");
                self.edge(&node, OWL, "hasSelf", Term::Literal(boolean))?;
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
                let node = self.restriction_node(property, depth)?;
                let qualified = !is_owl_thing(filler);
                self.cardinality_edge(&node, e, qualified, cardinality)?;
                if qualified {
                    let class = self.expression(filler, depth + 1)?;
                    self.edge(&node, OWL, "onClass", class)?;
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
                let node = self.restriction_subject(depth)?;
                self.budget.check(depth + 1)?;
                self.edge(&node, OWL, "onProperty", Term::Iri(property.clone()))?;
                let qualified = !is_rdfs_literal(range);
                self.cardinality_edge(&node, e, qualified, cardinality)?;
                if qualified {
                    let filler = self.data_range(range, depth + 1)?;
                    self.edge(&node, OWL, "onDataRange", filler)?;
                }
                Ok(term(&node))
            }
        }
    }
    fn cardinality_edge(
        &mut self,
        node: &Subject,
        expression: &ClassExpression,
        qualified: bool,
        cardinality: &owl_structural_model::Cardinality,
    ) -> Result<(), MappingError> {
        use ClassExpression::*;
        let predicate = match (expression, qualified) {
            (ObjectMinCardinality { .. } | DataMinCardinality { .. }, false) => "minCardinality",
            (ObjectMinCardinality { .. } | DataMinCardinality { .. }, true) => {
                "minQualifiedCardinality"
            }
            (ObjectMaxCardinality { .. } | DataMaxCardinality { .. }, false) => "maxCardinality",
            (ObjectMaxCardinality { .. } | DataMaxCardinality { .. }, true) => {
                "maxQualifiedCardinality"
            }
            (_, false) => "cardinality",
            (_, true) => "qualifiedCardinality",
        };
        let datatype =
            crate::vocabulary(xsd_datatypes::XsdNumericDatatype::NonNegativeInteger.iri());
        let value =
            Literal::typed(cardinality.as_str(), datatype).expect("fixed typed literal metadata");
        self.edge(node, OWL, predicate, Term::Literal(value))
    }
    fn chain(&mut self, properties: &[ObjectPropertyExpression]) -> Result<Term, MappingError> {
        let mut tail = Term::Iri(iri(RDF, "nil"));
        for property in properties.iter().rev() {
            self.budget.check(0)?;
            let cell = self.blank(1)?;
            let head = self.property(property, 1)?;
            tail = self.list_cell(&cell, head, tail)?;
        }
        Ok(tail)
    }
    fn list_cell(
        &mut self,
        cell: &Subject,
        member: Term,
        tail: Term,
    ) -> Result<Term, MappingError> {
        self.edge(cell, RDF, "first", member)?;
        self.edge(cell, RDF, "rest", tail)?;
        Ok(term(cell))
    }
    fn data_property_list(
        &mut self,
        properties: &[Iri<String>],
        depth: usize,
    ) -> Result<Term, MappingError> {
        let mut tail = Term::Iri(iri(RDF, "nil"));
        for property in properties.iter().rev() {
            let cell = self.blank(depth)?;
            tail = self.list_cell(&cell, Term::Iri(property.clone()), tail)?;
        }
        Ok(tail)
    }
    fn key(
        &mut self,
        properties: &owl_structural_model::KeyProperties,
    ) -> Result<Term, MappingError> {
        let mut tail = self.data_property_list(properties.data_properties(), 1)?;
        for property in properties.object_properties().iter().rev() {
            let cell = self.blank(1)?;
            let member = self.property(property, 1)?;
            tail = self.list_cell(&cell, member, tail)?;
        }
        Ok(tail)
    }
    fn reify(&mut self, base: &Triple, kind: &str, depth: usize) -> Result<Subject, MappingError> {
        let node = self.blank(depth)?;
        self.edge(&node, RDF, "type", Term::Iri(iri(OWL, kind)))?;
        self.edge(&node, OWL, "annotatedSource", term(base.subject()))?;
        self.edge(
            &node,
            OWL,
            "annotatedProperty",
            Term::Iri(base.predicate().clone()),
        )?;
        self.edge(&node, OWL, "annotatedTarget", base.object().clone())?;
        Ok(node)
    }
    fn annotations(
        &mut self,
        node: &Subject,
        annotations: &[Annotation],
        depth: usize,
    ) -> Result<(), MappingError> {
        for (index, a) in annotations.iter().enumerate() {
            let mut duplicate = false;
            for prior in &annotations[..index] {
                self.budget.check(depth)?;
                if a == prior {
                    duplicate = true;
                    break;
                }
            }
            if !duplicate {
                self.annotation(node, a, depth)?;
            }
        }
        Ok(())
    }
    fn annotation(
        &mut self,
        node: &Subject,
        a: &Annotation,
        depth: usize,
    ) -> Result<(), MappingError> {
        self.budget.node(depth)?;
        if structural_predicate(a.property()) {
            return Err(MappingError::Unsupported(
                "structural predicate as annotation property",
            ));
        }
        let base = Triple::new(
            node.clone(),
            a.property().clone(),
            annotation_term(a.value()),
        );
        self.push(base.clone())?;
        if !a.annotations().is_empty() {
            let reified = self.reify(&base, "Annotation", depth + 1)?;
            self.annotations(&reified, a.annotations().as_slice(), depth + 1)?;
        }
        Ok(())
    }
}
pub(crate) fn is_rdfs_literal(range: &DataRange) -> bool {
    matches!(range, DataRange::Datatype(name) if name == &iri(RDFS, "Literal"))
}

pub(crate) fn is_owl_thing(expression: &ClassExpression) -> bool {
    matches!(expression, ClassExpression::Named(name) if name == &iri(OWL, "Thing"))
}

fn annotation_term(value: &AnnotationValue) -> Term {
    match value {
        AnnotationValue::Iri(v) => Term::Iri(v.clone()),
        AnnotationValue::Literal(v) => Term::Literal(v.clone()),
        AnnotationValue::AnonymousIndividual(v) => Term::BlankNode(v.clone()),
    }
}
pub(crate) fn structural_predicate(p: &Iri<String>) -> bool {
    [
        iri(RDF, "type"),
        iri(RDF, "first"),
        iri(RDF, "rest"),
        iri(OWL, "annotatedSource"),
        iri(OWL, "annotatedProperty"),
        iri(OWL, "annotatedTarget"),
        iri(OWL, "onProperty"),
        iri(OWL, "onProperties"),
        iri(OWL, "intersectionOf"),
        iri(OWL, "unionOf"),
        iri(OWL, "complementOf"),
        iri(OWL, "datatypeComplementOf"),
        iri(OWL, "oneOf"),
        iri(OWL, "onDatatype"),
        iri(OWL, "withRestrictions"),
        iri(OWL, "someValuesFrom"),
        iri(OWL, "allValuesFrom"),
        iri(OWL, "hasValue"),
        iri(OWL, "hasSelf"),
        iri(OWL, "onClass"),
        iri(OWL, "onDataRange"),
        iri(OWL, "minCardinality"),
        iri(OWL, "maxCardinality"),
        iri(OWL, "cardinality"),
        iri(OWL, "minQualifiedCardinality"),
        iri(OWL, "maxQualifiedCardinality"),
        iri(OWL, "qualifiedCardinality"),
        iri(OWL, "inverseOf"),
        iri(OWL, "propertyChainAxiom"),
        iri(OWL, "hasKey"),
        iri(OWL, "equivalentClass"),
        iri(OWL, "disjointWith"),
        iri(OWL, "disjointUnionOf"),
        iri(OWL, "members"),
    ]
    .contains(p)
}
/// Translate one supported axiom using a fresh caller-owned blank-node scope.
///
/// The scope MUST be unique for this invocation relative to the destination graph
/// and anonymous individuals. The capped working set is discarded on any error;
/// no partial result is returned. RDF graph semantics erase duplicate annotation
/// occurrences; lists preserve property order and repetitions. This is not an
/// ontology parser, type-inference engine or full OWL RDF mapping.
pub fn map_axiom(
    axiom: &Axiom,
    scope: Iri<String>,
    limits: &Limits,
    cancellation: &CancellationToken,
) -> Result<MappedAxiom, MappingError> {
    crate::preflight::validate(axiom, &scope, limits, cancellation)?;
    let mut encoder = Encoder {
        budget: Budget::new(limits, cancellation)?,
        scope,
        next: 0,
        triples: Vec::new(),
    };
    if encoder.scope.as_str().len() > limits.max_term_bytes {
        return Err(MappingError::Limit("term bytes"));
    }
    let root = match axiom {
        Axiom::SubClassOf {
            sub_class,
            super_class,
            ..
        } => {
            let sub = encoder.expression(sub_class, 1)?;
            let sup = encoder.expression(super_class, 1)?;
            Triple::new(subject(&sub)?, iri(RDFS, "subClassOf"), sup)
        }
        Axiom::DisjointClasses { classes, .. } => match classes.as_slice() {
            [left, right] => {
                let left = encoder.expression(left, 1)?;
                let right = encoder.expression(right, 1)?;
                Triple::new(subject(&left)?, iri(OWL, "disjointWith"), right)
            }
            operands => {
                let node = encoder.blank(1)?;
                let list = encoder.class_list(operands, 2)?;
                encoder.edge(&node, OWL, "members", list)?;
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
            encoder.class_list(classes.as_slice(), 1)?,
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
            let property = encoder.property(property, 1)?;
            let class = encoder.expression(class, 1)?;
            Triple::new(subject(&property)?, iri(RDFS, local), class)
        }
        Axiom::DataPropertyDomain {
            property, domain, ..
        } => Triple::new(
            Subject::Iri(property.clone()),
            iri(RDFS, "domain"),
            encoder.expression(domain, 1)?,
        ),
        Axiom::DatatypeDefinition {
            datatype, range, ..
        } => Triple::new(
            Subject::Iri(datatype.clone()),
            iri(OWL, "equivalentClass"),
            encoder.data_range(range, 1)?,
        ),
        Axiom::DataPropertyRange {
            property, range, ..
        } => Triple::new(
            Subject::Iri(property.clone()),
            iri(RDFS, "range"),
            encoder.data_range(range, 1)?,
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
            let class = encoder.expression(class, 1)?;
            let properties = encoder.key(properties)?;
            Triple::new(subject(&class)?, iri(OWL, "hasKey"), properties)
        }
        Axiom::ClassAssertion {
            class, individual, ..
        } => {
            let class = encoder.expression(class, 1)?;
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
            let property = encoder.property(property, 2)?;
            encoder.negative_assertion(
                source,
                property,
                "targetIndividual",
                crate::assertions::individual_term(target),
            )?
        }
        Axiom::NegativeDataPropertyAssertion {
            property,
            source,
            value,
            ..
        } => encoder.negative_assertion(
            source,
            Term::Iri(property.clone()),
            "targetValue",
            Term::Literal(value.clone()),
        )?,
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
            let sub = encoder.property(sub_property, 1)?;
            let sup = encoder.property(super_property, 1)?;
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
            let sup = encoder.property(super_property, 1)?;
            let list = encoder.chain(chain.as_slice())?;
            Triple::new(subject(&sup)?, iri(OWL, "propertyChainAxiom"), list)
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
                    subject(&encoder.property(property, 1)?)?
                }
                crate::CharacteristicProperty::Data(property) => Subject::Iri(property.clone()),
            };
            crate::characteristic_triple(property, class)
        }
    };
    encoder.push(root.clone())?;
    if !axiom.annotations().is_empty() {
        let node = if matches!(
            axiom,
            Axiom::NegativeObjectPropertyAssertion { .. }
                | Axiom::NegativeDataPropertyAssertion { .. }
        ) || matches!(axiom, Axiom::DisjointClasses { classes, .. } if classes.as_slice().len() > 2)
        {
            root.subject().clone()
        } else {
            encoder.reify(&root, "Axiom", 1)?
        };
        encoder.annotations(&node, axiom.annotations().as_slice(), 1)?;
    }
    Ok(MappedAxiom {
        root,
        triples: encoder.triples,
    })
}
/// Validate and map before emitting, then await every destination write.
/// Destination failure/cancellation can leave an emitted prefix; transactionality
/// belongs to the sink. Successful return means the complete axiom was accepted.
pub async fn emit_axiom<S: TripleSink>(
    axiom: &Axiom,
    scope: Iri<String>,
    limits: &Limits,
    cancellation: &CancellationToken,
    sink: &mut S,
) -> Result<Triple, ReadError<S::Error>> {
    let mapped = map_axiom(axiom, scope, limits, cancellation)?;
    for triple in mapped.triples {
        if cancellation.is_cancelled() {
            return Err(MappingError::Cancelled.into());
        }
        sink.emit(triple).await.map_err(ReadError::Access)?;
        if cancellation.is_cancelled() {
            return Err(MappingError::Cancelled.into());
        }
    }
    Ok(mapped.root)
}
