//! Borrowed validation before any caller-owned payload is copied.
use crate::bounded::Budget;
use crate::{CancellationToken, Limits, MappingError};
use iri_rfc3987::Iri;
use owl_structural_model::{
    Annotation, Axiom, ClassExpression, ObjectPropertyExpression, SubObjectPropertyExpression,
};
use rdf_structural_model::{Literal, LiteralFacets};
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
    fn property(&mut self, p: &ObjectPropertyExpression, depth: usize) -> Result<(), MappingError> {
        self.budget.node(depth)?;
        match p {
            ObjectPropertyExpression::Named(v) | ObjectPropertyExpression::InverseOf(v) => {
                self.iri(v)
            }
        }
    }
    fn expression(&mut self, e: &ClassExpression, depth: usize) -> Result<(), MappingError> {
        self.budget.node(depth)?;
        match e {
            ClassExpression::Named(v) => self.iri(v),
            ClassExpression::ObjectSomeValuesFrom { property, filler }
            | ClassExpression::ObjectAllValuesFrom { property, filler } => {
                self.property(property, depth + 1)?;
                self.expression(filler, depth + 1)
            }
            _ => Err(MappingError::Unsupported(
                "class expression outside object some/all slice",
            )),
        }
    }
    fn literal(&mut self, value: &Literal) -> Result<(), MappingError> {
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
        match a.value() {
            owl_structural_model::AnnotationValue::Iri(v) => self.iri(v)?,
            owl_structural_model::AnnotationValue::Literal(v) => self.literal(v)?,
            owl_structural_model::AnnotationValue::AnonymousIndividual(v) => {
                self.iri(v.scope())?;
                self.text(v.label())?;
            }
        }
        for nested in a.annotations().as_slice() {
            self.annotation(nested, depth + 1)?;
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
        _ => {
            return Err(MappingError::Unsupported(
                "axiom outside declaration/subclass/property-chain slice",
            ));
        }
    }
    for a in axiom.annotations().as_slice() {
        input.annotation(a, 1)?;
    }
    Ok(())
}
