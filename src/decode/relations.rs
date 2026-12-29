//! Property and individual relation axioms (Mapping §3.2.5, Tables 16 and 17):
//! `owl:inverseOf`, `owl:equivalentProperty`, `owl:propertyDisjointWith`,
//! `owl:sameAs`, `owl:differentFrom`, and the `owl:AllDisjointProperties` and
//! `owl:AllDifferent` descriptors.
use crate::encode::name;
use hashbrown::HashSet;
use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, AxiomAnnotations, Individual, ObjectPropertyExpression};
use rdf_structural_model::{Subject, Term};

use super::{Decoder, optional};
use crate::assertions::{PropertyKind, individual};
use crate::encode::{OWL, RDF, iri, term};
use crate::{DeclarationLookup, MappingError, Pattern, RdfRead, ReadError};

/// The binary property relations of Table 16.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PropertyRelation {
    /// `owl:equivalentProperty`.
    Equivalent,
    /// `owl:propertyDisjointWith` and `owl:AllDisjointProperties`.
    Disjoint,
}

impl PropertyRelation {
    pub(super) fn of(predicate: &Iri<String>) -> Option<Self> {
        if predicate == name(OWL, "equivalentProperty") {
            Some(Self::Equivalent)
        } else if predicate == name(OWL, "propertyDisjointWith") {
            Some(Self::Disjoint)
        } else {
            None
        }
    }

    fn object(self, properties: Vec<ObjectPropertyExpression>) -> Result<Axiom, MappingError> {
        match self {
            Self::Equivalent => Axiom::equivalent_object_properties(properties),
            Self::Disjoint => Axiom::disjoint_object_properties(properties),
        }
        .map_err(|_| MappingError::Malformed("property relation requires two distinct operands"))
    }

    fn data(self, properties: Vec<Iri<String>>) -> Result<Axiom, MappingError> {
        match self {
            Self::Equivalent => Axiom::equivalent_data_properties(properties),
            Self::Disjoint => Axiom::disjoint_data_properties(properties),
        }
        .map_err(|_| MappingError::Malformed("property relation requires two distinct operands"))
    }
}

/// The individual relations of Table 17.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IndividualRelation {
    /// `owl:sameAs`.
    Same,
    /// `owl:differentFrom` and `owl:AllDifferent`.
    Different,
}

impl IndividualRelation {
    pub(super) fn of(predicate: &Iri<String>) -> Option<Self> {
        if predicate == name(OWL, "sameAs") {
            Some(Self::Same)
        } else if predicate == name(OWL, "differentFrom") {
            Some(Self::Different)
        } else {
            None
        }
    }

    fn axiom(self, individuals: Vec<Individual>) -> Result<Axiom, MappingError> {
        match self {
            Self::Same => Axiom::same_individual(individuals),
            Self::Different => Axiom::different_individuals(individuals),
        }
        .map_err(|_| MappingError::Malformed("individual relation requires two distinct operands"))
    }
}

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    /// `x owl:inverseOf y`: both operands are object property expressions.
    pub(super) async fn inverse_properties(
        &mut self,
    ) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        let first = self.property(&term(self.main.subject()), 1).await?;
        let second = self.property(self.main.object(), 1).await?;
        Ok(Axiom::inverse_object_properties(first, second))
    }

    /// A binary property relation, typed by its operands' declarations.
    pub(super) async fn property_relation(
        &mut self,
        relation: PropertyRelation,
    ) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        let operands = [term(self.main.subject()), self.main.object().clone()];
        self.typed_properties(relation, operands.into()).await
    }

    /// One operand list of object, or of data, properties.
    async fn typed_properties(
        &mut self,
        relation: PropertyRelation,
        operands: Vec<Term>,
    ) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        // bounded: operands come from one axiom and each is charged to the budget.
        let (mut object, mut data) = (Vec::new(), Vec::new());
        for operand in operands {
            self.budget.node(1)?;
            match &operand {
                Term::Iri(name) => match self
                    .property_kind(name, crate::ExpectedProperty::ObjectOrData)
                    .await?
                {
                    PropertyKind::Object => {
                        object.push(ObjectPropertyExpression::named(name.clone()))
                    }
                    PropertyKind::Data => data.push(name.clone()),
                    PropertyKind::Annotation => {
                        return Err(MappingError::property_typing(
                            crate::ExpectedProperty::ObjectOrData,
                            name,
                        )
                        .into());
                    }
                },
                _ => object.push(self.property(&operand, 1).await?),
            }
        }
        match (object.is_empty(), data.is_empty()) {
            (false, true) => Ok(relation.object(object)?),
            (true, false) => Ok(relation.data(data)?),
            _ => Err(
                MappingError::Malformed("property relation mixes object and data properties")
                    .into(),
            ),
        }
    }

    /// `x owl:sameAs y` or `x owl:differentFrom y`.
    pub(super) fn individual_relation(
        &mut self,
        relation: IndividualRelation,
    ) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        self.budget.node(2)?;
        let first = individual(&term(self.main.subject()))?;
        let second = individual(self.main.object())?;
        Ok(relation.axiom(vec![first, second])?)
    }

    /// An `owl:AllDisjointProperties` or `owl:AllDifferent` descriptor, with
    /// its directly attached annotations.
    pub(super) async fn nary_relation(&mut self) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        let node = self.main.subject().clone();
        if !matches!(node, Subject::BlankNode(_)) {
            return Err(
                MappingError::Malformed("n-ary relation requires a blank descriptor").into(),
            );
        }
        self.budget.node(1)?;
        let rows = self
            .rows(Pattern {
                subject: Some(&node),
                ..Pattern::default()
            })
            .await?;
        let different = self.main.object() == name(OWL, "AllDifferent");
        let members = match (
            optional(&rows, OWL, "members")?,
            optional(&rows, OWL, "distinctMembers")?,
        ) {
            (Some(list), None) => list.clone(),
            (None, Some(list)) if different => list.clone(),
            _ => {
                return Err(
                    MappingError::Malformed("n-ary relation requires one member list").into(),
                );
            }
        };
        // bounded: list cells and members are charged to the budget.
        let (mut tail, mut visited, mut operands) = (members, HashSet::new(), Vec::new());
        while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
            operands.push(member);
        }
        let axiom = if different {
            let individuals = operands
                .iter()
                .map(individual)
                .collect::<Result<Vec<_>, _>>()?;
            IndividualRelation::Different.axiom(individuals)?
        } else {
            self.typed_properties(PropertyRelation::Disjoint, operands)
                .await?
        };
        let mut path = vec![node];
        let mut annotations = Vec::new();
        let structural = [
            iri(RDF, "type"),
            iri(OWL, "members"),
            iri(OWL, "distinctMembers"),
        ];
        for row in rows {
            if !structural.contains(row.predicate()) {
                annotations.push(self.attached_annotation(&row, 1, &mut path).await?);
            }
        }
        Ok(axiom.with_annotations(AxiomAnnotations::new(annotations)))
    }
}
