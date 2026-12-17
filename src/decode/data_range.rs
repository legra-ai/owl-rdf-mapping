//! Named datatypes and recursive data ranges.
use super::{Decoder, allowed, one, optional};
use crate::DeclarationLookup;
use crate::encode::name;
use crate::encode::{OWL, RDF, RDFS, iri, subject, term};
use crate::{MappingError, RdfRead, ReadError};
use iri_rfc3987::Iri;
use owl_structural_model::{
    Axiom, ClassExpression, DataRange, FacetRestriction, ObjectPropertyExpression, VocabularyTerm,
};
use rdf_structural_model::{Subject, Term};

impl<R: RdfRead, D: DeclarationLookup<R::Error>> Decoder<'_, R, D> {
    /// True when the named resource is a datatype: a built-in OWL 2
    /// datatype, `rdfs:Literal`, or a resource typed `rdfs:Datatype`.
    async fn is_datatype(&mut self, datatype: &Iri<String>) -> Result<bool, ReadError<R::Error>> {
        if datatype == name(RDFS, "Literal")
            || owl_structural_model::OwlDatatype::from_iri(datatype).is_some()
        {
            return Ok(true);
        }
        self.has_type(datatype, iri(RDFS, "Datatype")).await
    }

    /// Mapping §3.2.5 Table 16: `x owl:equivalentClass y` is a datatype
    /// definition when `x` is a datatype and an EquivalentClasses axiom over
    /// two class expressions otherwise.
    pub(super) async fn equivalence(&mut self) -> Result<Axiom, ReadError<R::Error>> {
        let main = self.main;
        if let Subject::Iri(name) = main.subject()
            && self.is_datatype(name).await?
        {
            let datatype = self.named_datatype(&term(main.subject()), 1).await?;
            let range = self.data_range(main.object(), 1, &mut Vec::new()).await?;
            return Ok(Axiom::datatype_definition(datatype, range));
        }
        let left = self
            .expression(term(main.subject()), 1, &mut Vec::new())
            .await?;
        let right = self
            .expression(main.object().clone(), 1, &mut Vec::new())
            .await?;
        Ok(Axiom::equivalent_classes(vec![left, right])
            .map_err(|_| MappingError::Malformed("equivalentClass requires distinct classes"))?)
    }

    pub(super) async fn named_datatype(
        &mut self,
        value: &Term,
        depth: usize,
    ) -> Result<Iri<String>, ReadError<R::Error>> {
        self.budget.node(depth)?;
        let Term::Iri(datatype) = value else {
            return Err(
                MappingError::Unsupported("data restriction requires a named datatype").into(),
            );
        };
        let known = datatype == name(RDFS, "Literal")
            || owl_structural_model::OwlDatatype::from_iri(datatype).is_some()
            || self.has_type(datatype, iri(RDFS, "Datatype")).await?;
        if !known || self.has_type(datatype, iri(OWL, "Class")).await? {
            return Err(MappingError::DatatypeTyping(datatype.to_string()).into());
        }
        Ok(datatype.clone())
    }

    pub(super) fn data_range<'a>(
        &'a mut self,
        value: &'a Term,
        depth: usize,
        path: &'a mut Vec<Subject>,
    ) -> crate::bounded::ReadFuture<'a, DataRange, R::Error> {
        Box::pin(async move {
            if matches!(value, Term::Iri(_)) {
                return self
                    .named_datatype(value, depth)
                    .await
                    .map(DataRange::Datatype);
            }
            self.budget.node(depth)?;
            let Term::BlankNode(blank) = value else {
                return Err(
                    MappingError::Malformed("data range requires a datatype resource").into(),
                );
            };
            let node = Subject::BlankNode(blank.clone());
            if path.contains(&node) {
                return Err(MappingError::Cycle.into());
            }
            // bounded: the data range recursion path holds one node per nesting level;
            // `budget.node(depth)` refuses depth beyond `max_depth`, and each node
            // is charged to `max_nodes`.
            path.push(node.clone());
            let rows = self.outgoing(&node).await?;
            allowed(
                &rows,
                &[
                    (RDF, "type"),
                    (OWL, "intersectionOf"),
                    (OWL, "unionOf"),
                    (OWL, "datatypeComplementOf"),
                    (OWL, "oneOf"),
                    (OWL, "onDatatype"),
                    (OWL, "withRestrictions"),
                ],
            )?;
            if one(&rows, RDF, "type")? != name(RDFS, "Datatype") {
                return Err(
                    MappingError::Malformed("compound range requires rdfs:Datatype").into(),
                );
            }
            let intersection = optional(&rows, OWL, "intersectionOf")?;
            let union = optional(&rows, OWL, "unionOf")?;
            let complement = optional(&rows, OWL, "datatypeComplementOf")?;
            let enumeration = optional(&rows, OWL, "oneOf")?;
            let datatype = optional(&rows, OWL, "onDatatype")?;
            let facets = optional(&rows, OWL, "withRestrictions")?;
            let range = match (
                intersection,
                union,
                complement,
                enumeration,
                datatype,
                facets,
            ) {
                (Some(list), None, None, None, None, None)
                | (None, Some(list), None, None, None, None) => {
                    let mut tail = list.clone();
                    // bounded: each list cell and its member are charged to the node budget.
                    let mut visited = Vec::new();
                    let mut members = Vec::new();
                    while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
                        members.push(self.data_range(&member, depth + 1, path).await?);
                    }
                    let build = if intersection.is_some() {
                        DataRange::data_intersection_of
                    } else {
                        DataRange::data_union_of
                    };
                    build(members).map_err(|_| {
                        MappingError::Malformed("data range requires at least two operands")
                    })?
                }
                (None, None, Some(inner), None, None, None) => {
                    DataRange::data_complement_of(self.data_range(inner, depth + 1, path).await?)
                }
                (None, None, None, Some(list), None, None) => {
                    let mut tail = list.clone();
                    // bounded: each list cell and its member are charged to the node budget.
                    let mut visited = Vec::new();
                    let mut values = Vec::new();
                    while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
                        self.budget.node(depth + 1)?;
                        let Term::Literal(literal) = member else {
                            return Err(MappingError::Malformed(
                                "data enumeration member must be literal",
                            )
                            .into());
                        };
                        crate::preflight::check_literal(&literal)?;
                        values.push(literal);
                    }
                    DataRange::data_one_of(values).map_err(|_| {
                        MappingError::Malformed("data enumeration requires at least one literal")
                    })?
                }
                (None, None, None, None, Some(base), Some(list)) => {
                    let datatype = self.named_datatype(base, depth + 1).await?;
                    let mut tail = list.clone();
                    // bounded: each list cell and its member are charged to the node budget.
                    let mut visited = Vec::new();
                    let mut restrictions = Vec::new();
                    while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
                        self.budget.node(depth + 1)?;
                        let Term::BlankNode(facet) = member else {
                            return Err(
                                MappingError::Malformed("facet descriptor must be blank").into()
                            );
                        };
                        let rows = self.outgoing(&Subject::BlankNode(facet)).await?;
                        let [statement] = rows.as_slice() else {
                            return Err(MappingError::Malformed(
                                "facet descriptor requires one statement",
                            )
                            .into());
                        };
                        let Term::Literal(value) = statement.object() else {
                            return Err(
                                MappingError::Malformed("facet value must be literal").into()
                            );
                        };
                        crate::preflight::check_literal(value)?;
                        restrictions.push(FacetRestriction::new(
                            statement.predicate().clone(),
                            value.clone(),
                        ));
                    }
                    DataRange::datatype_restriction(datatype, restrictions).map_err(|_| {
                        MappingError::Malformed("datatype restriction requires at least one facet")
                    })?
                }
                _ => {
                    return Err(MappingError::Malformed(
                        "exactly one data range operator required",
                    )
                    .into());
                }
            };
            path.pop();
            Ok(range)
        })
    }

    pub(super) async fn data_quantifier(
        &mut self,
        properties: Vec<Iri<String>>,
        value: &Term,
        some: bool,
        depth: usize,
    ) -> Result<ClassExpression, ReadError<R::Error>> {
        let range = self.data_range(value, depth, &mut Vec::new()).await?;
        let build = if some {
            ClassExpression::data_some_values_from
        } else {
            ClassExpression::data_all_values_from
        };
        build(properties, range).map_err(|_| {
            MappingError::Malformed("data restriction requires at least one property").into()
        })
    }

    pub(super) async fn data_properties(
        &mut self,
        head: &Term,
        depth: usize,
    ) -> Result<Vec<Iri<String>>, ReadError<R::Error>> {
        let mut tail = head.clone();
        // bounded: each list cell and its member are charged to the node budget.
        let mut visited = Vec::new();
        let mut properties = Vec::new();
        while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
            self.budget.node(depth)?;
            let Term::Iri(property) = member else {
                return Err(
                    MappingError::Malformed("data property list member must be IRI").into(),
                );
            };
            if !matches!(
                self.property_kind(&property).await?,
                crate::assertions::PropertyKind::Data
            ) {
                return Err(MappingError::PropertyTyping(property.to_string()).into());
            }
            properties.push(property);
        }
        if properties.is_empty() {
            return Err(
                MappingError::Malformed("data restriction requires at least one property").into(),
            );
        }
        Ok(properties)
    }

    pub async fn property(
        &mut self,
        value: &Term,
        depth: usize,
    ) -> Result<ObjectPropertyExpression, ReadError<R::Error>> {
        self.budget.node(depth)?;
        match value {
            Term::Iri(p) => {
                self.object_property(p).await?;
                Ok(ObjectPropertyExpression::named(p.clone()))
            }
            Term::BlankNode(_) => {
                let rows = self.outgoing(&subject(value)?).await?;
                allowed(&rows, &[(OWL, "inverseOf")])?;
                let Term::Iri(p) = one(&rows, OWL, "inverseOf")? else {
                    return Err(
                        MappingError::Malformed("inverse must name an object property").into(),
                    );
                };
                self.object_property(p).await?;
                Ok(ObjectPropertyExpression::inverse_of(p.clone()))
            }
            _ => Err(MappingError::Malformed("object property resource required").into()),
        }
    }
}
