//! Borrowed validation before any caller-owned payload is copied.
use crate::bounded::Budget;
use crate::{CancellationToken, Limits, MappingError};
use iri_rfc3987::Iri;
use owl_structural_model::{
    Annotation, AnnotationSubject, AnnotationValue, Axiom, ClassExpression, DataRange, Individual,
    ObjectPropertyExpression, SubObjectPropertyExpression,
};
use rdf_structural_model::{BlankNodeId, Literal, LiteralFacets};
mod relations;

struct Input<'a> {
    budget: Budget<'a>,
    bytes: usize,
}
impl Input<'_> {
    fn text(&mut self, value: &str) -> Result<(), MappingError> {
        self.budget.check(0)?;
        if value.len() > self.budget.limits.max_term_bytes {
            return Err(MappingError::Limit("term bytes"));
        }
        self.bytes = self
            .bytes
            .checked_add(value.len())
            .ok_or(MappingError::Limit("input bytes"))?;
        if self.bytes > self.budget.limits.max_total_bytes {
            return Err(MappingError::Limit("input bytes"));
        }
        Ok(())
    }
    fn iri(&mut self, value: &Iri<String>) -> Result<(), MappingError> {
        self.text(value.as_str())
    }
    fn individual(&mut self, value: &Individual, depth: usize) -> Result<(), MappingError> {
        self.budget.node(depth)?;
        match value {
            Individual::Named(iri) => self.iri(iri),
            Individual::Anonymous(blank) => self.blank(blank),
        }
    }
    fn property(&mut self, p: &ObjectPropertyExpression, depth: usize) -> Result<(), MappingError> {
        self.budget.node(depth)?;
        match p {
            ObjectPropertyExpression::Named(v) | ObjectPropertyExpression::InverseOf(v) => {
                self.iri(v)
            }
        }
    }
    fn data_range(&mut self, range: &DataRange, depth: usize) -> Result<(), MappingError> {
        self.budget.node(depth)?;
        match range {
            DataRange::Datatype(iri) | DataRange::NaryDatatype { datatype: iri, .. } => {
                self.iri(iri)
            }
            DataRange::DataIntersectionOf(members) | DataRange::DataUnionOf(members) => {
                for member in members.as_slice() {
                    self.data_range(member, depth + 1)?;
                }
                Ok(())
            }
            DataRange::DataComplementOf(range) => self.data_range(range, depth + 1),
            DataRange::DataOneOf(values) => {
                for value in values.as_slice() {
                    self.budget.node(depth + 1)?;
                    self.literal(value)?;
                }
                Ok(())
            }
            DataRange::DatatypeRestriction {
                datatype,
                restrictions,
            } => {
                self.budget.node(depth + 1)?;
                self.iri(datatype)?;
                for facet in restrictions.as_slice() {
                    self.budget.node(depth + 1)?;
                    self.iri(facet.facet())?;
                    self.literal(facet.value())?;
                }
                Ok(())
            }
        }
    }
    fn expression(&mut self, e: &ClassExpression, depth: usize) -> Result<(), MappingError> {
        self.budget.node(depth)?;
        match e {
            ClassExpression::Named(v) => self.iri(v),
            ClassExpression::ObjectIntersectionOf(operands)
            | ClassExpression::ObjectUnionOf(operands) => {
                for operand in operands.as_slice() {
                    self.expression(operand, depth + 1)?;
                }
                Ok(())
            }
            ClassExpression::ObjectComplementOf(operand) => self.expression(operand, depth + 1),
            ClassExpression::ObjectOneOf(operands) => {
                for operand in operands.as_slice() {
                    self.individual(operand, depth + 1)?;
                }
                Ok(())
            }
            ClassExpression::ObjectSomeValuesFrom { property, filler }
            | ClassExpression::ObjectAllValuesFrom { property, filler } => {
                self.property(property, depth + 1)?;
                self.expression(filler, depth + 1)
            }
            ClassExpression::ObjectHasValue {
                property,
                individual,
            } => {
                self.property(property, depth + 1)?;
                self.individual(individual, depth + 1)
            }
            ClassExpression::ObjectHasSelf { property } => self.property(property, depth + 1),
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
                self.property(property, depth + 1)?;
                self.text(cardinality.as_str())?;
                if !crate::encode::is_owl_thing(filler) {
                    self.expression(filler, depth + 1)?;
                }
                Ok(())
            }
            ClassExpression::DataSomeValuesFrom { properties, range }
            | ClassExpression::DataAllValuesFrom { properties, range } => {
                for property in properties.as_slice() {
                    self.budget.node(depth + 1)?;
                    self.iri(property)?;
                }
                self.data_range(range, depth + 1)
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
                self.budget.node(depth + 1)?;
                self.iri(property)?;
                self.text(cardinality.as_str())?;
                if !crate::encode::is_rdfs_literal(range) {
                    self.data_range(range, depth + 1)?;
                }
                Ok(())
            }
            ClassExpression::DataHasValue { property, value } => {
                self.budget.node(depth + 1)?;
                self.iri(property)?;
                self.budget.node(depth + 1)?;
                self.literal(value)
            }
        }
    }
    fn literal(&mut self, value: &Literal) -> Result<(), MappingError> {
        check_literal(value)?;
        if crate::bounded::literal_bytes(value)? > self.budget.limits.max_term_bytes {
            return Err(MappingError::Limit("term bytes"));
        }
        self.text(value.lexical())?;
        self.iri(value.metadata().datatype())?;
        match value.metadata().facets() {
            LiteralFacets::None => Ok(()),
            LiteralFacets::Language(tag) | LiteralFacets::Directional { language: tag, .. } => {
                self.text(tag.as_str())
            }
        }
    }
    fn annotation(&mut self, a: &Annotation, depth: usize) -> Result<(), MappingError> {
        self.budget.node(depth)?;
        self.iri(a.property())?;
        self.annotation_value(a.value())?;
        self.annotation_list(a.annotations().as_slice(), depth + 1)
    }
    fn blank(&mut self, value: &BlankNodeId) -> Result<(), MappingError> {
        if crate::bounded::blank_bytes(value)? > self.budget.limits.max_term_bytes {
            return Err(MappingError::Limit("term bytes"));
        }
        self.iri(value.scope())?;
        self.text(value.label())
    }
    fn annotation_value(&mut self, value: &AnnotationValue) -> Result<(), MappingError> {
        match value {
            AnnotationValue::Iri(v) => self.iri(v),
            AnnotationValue::Literal(v) => self.literal(v),
            AnnotationValue::AnonymousIndividual(v) => self.blank(v),
        }
    }
    fn annotation_list(
        &mut self,
        annotations: &[Annotation],
        depth: usize,
    ) -> Result<(), MappingError> {
        for annotation in annotations {
            self.annotation(annotation, depth)?;
        }
        // bounded: inputs were validated above; at most max_nodes siblings,
        // each containing at most the same per-call node/byte budget.
        for (index, a) in annotations.iter().enumerate() {
            for b in &annotations[..index] {
                self.budget.check(depth)?;
                if a.property() == b.property()
                    && a.value() == b.value()
                    && a.annotations() != b.annotations()
                {
                    return Err(MappingError::Unsupported(
                        "sibling annotation identity collision in RDF projection",
                    ));
                }
            }
        }
        Ok(())
    }
}
pub(crate) fn validate(
    axiom: &Axiom,
    scope: &Iri<String>,
    limits: &Limits,
    cancel: &CancellationToken,
) -> Result<(), MappingError> {
    let mut input = Input {
        budget: Budget::new(limits, cancel)?,
        bytes: 0,
    };
    input.iri(scope)?;
    match axiom {
        Axiom::Declaration { entity, .. } => {
            input.budget.node(1)?;
            input.iri(entity.iri())?;
        }
        Axiom::SubClassOf {
            sub_class,
            super_class,
            ..
        } => {
            input.expression(sub_class, 1)?;
            input.expression(super_class, 1)?;
        }
        Axiom::DisjointClasses { classes, .. } => {
            let operand_depth = if classes.as_slice().len() == 2 { 1 } else { 2 };
            for class in classes.as_slice() {
                input.expression(class, operand_depth)?;
            }
        }
        Axiom::DisjointUnion { class, classes, .. } => {
            input.iri(class)?;
            for operand in classes.as_slice() {
                input.expression(operand, 1)?;
            }
        }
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
            input.property(property, 1)?;
            input.expression(class, 1)?;
        }
        Axiom::DataPropertyDomain {
            property, domain, ..
        } => {
            input.budget.node(1)?;
            input.iri(property)?;
            input.expression(domain, 1)?;
        }
        Axiom::DataPropertyRange {
            property, range, ..
        } => {
            input.budget.node(1)?;
            input.iri(property)?;
            input.data_range(range.as_data_range(), 1)?;
        }
        Axiom::DatatypeDefinition {
            datatype, range, ..
        } => {
            input.budget.node(1)?;
            input.iri(datatype)?;
            input.data_range(range, 1)?;
        }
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
            for operand in [property, target] {
                input.budget.node(1)?;
                input.iri(operand)?;
            }
        }
        Axiom::HasKey {
            class, properties, ..
        } => {
            input.expression(class, 1)?;
            for property in properties.object_properties() {
                input.property(property, 1)?;
            }
            for property in properties.data_properties() {
                input.budget.node(1)?;
                input.iri(property)?;
            }
        }
        Axiom::ClassAssertion {
            class, individual, ..
        } => {
            if let ClassExpression::Named(value) = class
                && crate::assertions::ambiguous_class(value)
            {
                return Err(MappingError::Unsupported(
                    "class assertion collides with reserved RDF mapping type",
                ));
            }
            input.expression(class, 1)?;
            input.individual(individual, 1)?;
        }
        Axiom::ObjectPropertyAssertion {
            property,
            source,
            target,
            ..
        } => {
            let (ObjectPropertyExpression::Named(predicate)
            | ObjectPropertyExpression::InverseOf(predicate)) = property;
            crate::assertions::assertion_predicate(predicate)?;
            input.property(property, 1)?;
            for value in [source, target] {
                input.individual(value, 1)?;
            }
        }
        Axiom::DataPropertyAssertion {
            property,
            source,
            value: target,
            ..
        } => {
            crate::assertions::assertion_predicate(property)?;
            input.budget.node(1)?;
            input.iri(property)?;
            input.individual(source, 1)?;
            input.budget.node(1)?;
            input.literal(target)?;
        }
        Axiom::NegativeObjectPropertyAssertion {
            property,
            source,
            target,
            ..
        } => {
            input.property(property, 2)?;
            input.individual(source, 2)?;
            input.individual(target, 2)?;
        }
        Axiom::NegativeDataPropertyAssertion {
            property,
            source,
            value,
            ..
        } => {
            input.budget.node(2)?;
            input.iri(property)?;
            input.individual(source, 2)?;
            input.budget.node(2)?;
            input.literal(value)?;
        }
        Axiom::AnnotationAssertion {
            property,
            subject,
            value,
            ..
        } => {
            crate::assertions::annotation_assertion_predicate(property)?;
            input.iri(property)?;
            input.budget.node(1)?;
            match subject {
                AnnotationSubject::Iri(v) => input.iri(v)?,
                AnnotationSubject::AnonymousIndividual(v) => input.blank(v)?,
            }
            input.budget.node(1)?;
            input.annotation_value(value)?;
        }
        Axiom::SubObjectPropertyOf {
            sub_property: SubObjectPropertyExpression::Property(sub_property),
            super_property,
            ..
        } => {
            input.property(sub_property, 1)?;
            input.property(super_property, 1)?;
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
        } => {
            for operand in [sub_property, super_property] {
                input.budget.node(1)?;
                input.iri(operand)?;
            }
        }
        Axiom::SubObjectPropertyOf {
            sub_property: SubObjectPropertyExpression::Chain(chain),
            super_property,
            ..
        } => {
            input.property(super_property, 1)?;
            for p in chain.as_slice() {
                input.property(p, 1)?;
            }
        }
        _ if input.relation(axiom)? => {}
        _ => {
            let (property, _) = crate::characteristic(axiom).ok_or(MappingError::Unsupported(
                "axiom outside supported mapping slice",
            ))?;
            match property {
                crate::CharacteristicProperty::Object(property) => input.property(property, 1)?,
                crate::CharacteristicProperty::Data(property) => {
                    input.budget.node(1)?;
                    input.iri(property)?;
                }
            }
        }
    }
    input.annotation_list(axiom.annotations().as_slice(), 1)?;
    if matches!(
        axiom,
        Axiom::NegativeObjectPropertyAssertion { .. } | Axiom::NegativeDataPropertyAssertion { .. }
    ) && axiom
        .annotations()
        .as_slice()
        .iter()
        .any(|annotation| crate::assertions::negative_field(annotation.property()))
    {
        return Err(MappingError::Unsupported(
            "annotation property collides with negative assertion field",
        ));
    }
    Ok(())
}

/// Validate one ontology header annotation before any triple is emitted.
pub(crate) fn validate_annotation(
    annotation: &Annotation,
    scope: &Iri<String>,
    limits: &Limits,
    cancel: &CancellationToken,
) -> Result<(), MappingError> {
    let mut input = Input {
        budget: Budget::new(limits, cancel)?,
        bytes: 0,
    };
    input.iri(scope)?;
    input.annotation(annotation, 1)
}

pub(crate) fn check_literal(value: &Literal) -> Result<(), MappingError> {
    if value.metadata().datatype().as_str()
        == "http://www.w3.org/1999/02/22-rdf-syntax-ns#PlainLiteral"
        || matches!(value.metadata().facets(), LiteralFacets::Directional { .. })
    {
        return Err(MappingError::Unsupported(
            "rdf:PlainLiteral conversion and RDF directional literals",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use owl_structural_model::{AnnotationValue, AxiomAnnotations};
    use rdf_structural_model::BlankNodeId;
    fn iri(s: &str) -> Iri<String> {
        Iri::parse_owned(s.to_owned()).unwrap()
    }
    fn axiom(value: AnnotationValue) -> Axiom {
        Axiom::sub_class_of(
            ClassExpression::named(iri("urn:A")),
            ClassExpression::named(iri("urn:B")),
        )
        .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:a"),
            value,
        )]))
    }
    #[test]
    fn composite_blank_size_is_checked_in_borrowed_preflight() {
        let scope = format!("urn:{}", "s".repeat(46));
        let label = "l".repeat(20);
        let a = axiom(AnnotationValue::AnonymousIndividual(
            BlankNodeId::try_new(iri(&scope), label).unwrap(),
        ));
        let limits = Limits {
            max_term_bytes: 64,
            ..Limits::default()
        };
        assert_eq!(
            validate(&a, &iri("urn:s"), &limits, &CancellationToken::default()),
            Err(MappingError::Limit("term bytes"))
        );
    }
    #[test]
    fn composite_literal_size_is_checked_in_borrowed_preflight() {
        let a = axiom(AnnotationValue::Literal(Literal::string("x".repeat(36))));
        let limits = Limits {
            max_term_bytes: 64,
            ..Limits::default()
        };
        assert_eq!(
            validate(&a, &iri("urn:s"), &limits, &CancellationToken::default()),
            Err(MappingError::Limit("term bytes"))
        );
    }
    #[test]
    fn composite_preflight_exact_size_boundary_accepts_both_literal_and_blank() {
        let literal = Literal::string("x".repeat(36));
        let literal_size = crate::bounded::literal_bytes(&literal).unwrap();
        let blank = BlankNodeId::try_new(
            iri("urn:abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz"),
            "label".to_owned(),
        )
        .unwrap();
        let blank_size = crate::bounded::blank_bytes(&blank).unwrap();
        for (value, size) in [
            (AnnotationValue::Literal(literal), literal_size),
            (AnnotationValue::AnonymousIndividual(blank), blank_size),
        ] {
            let a = axiom(value);
            let limits = Limits {
                max_term_bytes: size,
                ..Limits::default()
            };
            assert!(validate(&a, &iri("urn:s"), &limits, &CancellationToken::default()).is_ok());
            let limits = Limits {
                max_term_bytes: size - 1,
                ..Limits::default()
            };
            assert_eq!(
                validate(&a, &iri("urn:s"), &limits, &CancellationToken::default()),
                Err(MappingError::Limit("term bytes"))
            );
        }
    }
}
