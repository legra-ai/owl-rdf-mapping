//! RDF lists: class lists, disjointness descriptors, chains and keys.
use super::{Decoder, allowed, one};
use crate::DeclarationLookup;
use crate::encode::name;
use crate::encode::{OWL, RDF, subject};
use crate::{MappingError, Pattern, RdfRead, ReadError};
use hashbrown::HashSet;
use owl_structural_model::{
    Axiom, AxiomAnnotations, ClassExpression, KeyProperties, ObjectPropertyChain,
    ObjectPropertyExpression,
};
use rdf_structural_model::{Subject, Term};

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    pub(super) async fn next_list_member(
        &mut self,
        tail: &mut Term,
        visited: &mut HashSet<Subject>,
    ) -> Result<Option<Term>, ReadError<R::Error, D::Error>> {
        if *tail == name(RDF, "nil") {
            return Ok(None);
        }
        if let Term::Iri(terminator) = tail {
            return Err(MappingError::ListTerminator(terminator.to_string()).into());
        }
        self.budget.blank(1)?;
        let node = subject(tail)?;
        if !visited.insert(node.clone()) {
            return Err(MappingError::Cycle.into());
        }
        let before = self.budget.spent();
        let rows = self.outgoing(&node).await?;
        allowed(&rows, &[(RDF, "first"), (RDF, "rest")])?;
        let member = one(&rows, RDF, "first")?.clone();
        *tail = one(&rows, RDF, "rest")?.clone();
        self.budget.give_back_rows_to(before);
        Ok(Some(member))
    }

    pub(super) async fn class_list(
        &mut self,
        list: &Term,
        depth: usize,
        path: &mut Vec<Subject>,
    ) -> Result<Vec<ClassExpression>, ReadError<R::Error, D::Error>> {
        let mut tail = list.clone();
        // bounded: each list cell and its member are charged to the budget.
        let mut visited = HashSet::new();
        let mut members = Vec::new();
        while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
            members.push(self.expression(member, depth, path).await?);
        }
        Ok(members)
    }

    pub(super) async fn all_disjoint_classes(
        &mut self,
    ) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        let node = self.main.subject();
        if !matches!(node, Subject::BlankNode(_)) {
            return Err(
                MappingError::Malformed("AllDisjointClasses requires a blank descriptor").into(),
            );
        }
        self.budget.node(1)?;
        let rows = self
            .rows(Pattern {
                subject: Some(node),
                ..Pattern::default()
            })
            .await?;
        if one(&rows, RDF, "type")? != self.main.object() {
            return Err(MappingError::Malformed("wrong AllDisjointClasses descriptor type").into());
        }
        let members = self
            .class_list(one(&rows, OWL, "members")?, 2, &mut vec![node.clone()])
            .await?;
        let axiom = Axiom::disjoint_classes(members)
            .map_err(|_| MappingError::Malformed("class list requires at least two operands"))?;
        let mut path = vec![node.clone()];
        let mut annotations = Vec::new();
        for row in rows {
            if row.predicate() != name(RDF, "type") && row.predicate() != name(OWL, "members") {
                annotations.push(self.attached_annotation(&row, 1, &mut path).await?);
            }
        }
        Ok(axiom.with_annotations(AxiomAnnotations::new(annotations)))
    }

    pub(super) async fn chain(
        &mut self,
        head: &Term,
    ) -> Result<ObjectPropertyChain, ReadError<R::Error, D::Error>> {
        let mut tail = head.clone();
        // bounded: list cells and resulting source occurrences consume the node budget.
        let mut visited = HashSet::new();
        let mut members = Vec::new();
        while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
            members.push(self.property(&member, 1).await?);
        }
        ObjectPropertyChain::try_new(members).map_err(|_| {
            MappingError::Malformed("property chain requires at least two members").into()
        })
    }

    pub(super) async fn key(
        &mut self,
        head: &Term,
    ) -> Result<KeyProperties, ReadError<R::Error, D::Error>> {
        use crate::assertions::PropertyKind;
        let mut tail = head.clone();
        // bounded: the shared list reader charges each cell and each operand is charged below.
        let mut visited = HashSet::new();
        let mut object = Vec::new();
        let mut data = Vec::new();
        while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
            if let Term::Iri(property) = member {
                self.budget.node(1)?;
                match self
                    .property_kind(&property, crate::ExpectedProperty::ObjectOrData)
                    .await?
                {
                    PropertyKind::Object => object.push(ObjectPropertyExpression::named(property)),
                    PropertyKind::Data => data.push(property),
                    PropertyKind::Annotation => {
                        return Err(MappingError::property_typing(
                            crate::ExpectedProperty::ObjectOrData,
                            &property,
                        )
                        .into());
                    }
                }
            } else {
                object.push(self.property(&member, 1).await?);
            }
        }
        KeyProperties::try_new(object, data)
            .map_err(|_| MappingError::Malformed("key requires at least one property").into())
    }
}
