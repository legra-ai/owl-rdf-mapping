//! Rooted, graph-scoped reverse mapping with explicit object-property typing.
use crate::bounded::Budget;
use crate::encode::{OWL, RDF, RDFS, XSD_BOOLEAN, iri, subject, term};
use crate::{CancellationToken, Limits, MappingError, Pattern, RdfRead, ReadError, TripleCursor};
use iri_rfc3987::Iri;
use owl_structural_model::{
    Axiom, AxiomAnnotations, Cardinality, ClassExpression, DataRange, Entity, FacetRestriction,
    KeyProperties, ObjectPropertyChain, ObjectPropertyExpression, SubObjectPropertyExpression,
    VocabularyTerm,
};
use rdf_structural_model::{Subject, Term, Triple};

fn nonnegative_integer(term: &Term) -> Result<Cardinality, MappingError> {
    use xsd_datatypes::XsdNumericDatatype;
    let Term::Literal(literal) = term else {
        return Err(MappingError::Malformed(
            "cardinality requires a numeric literal",
        ));
    };
    let datatype = XsdNumericDatatype::try_from_iri(literal.metadata().datatype().as_str())
        .map_err(|_| MappingError::Unsupported("cardinality literal datatype"))?;
    let value = datatype
        .parse_lexical(literal.lexical())
        .map_err(|_| MappingError::Malformed("invalid numeric cardinality literal"))?;
    if !value.is_member_of(XsdNumericDatatype::NonNegativeInteger) {
        return Err(MappingError::Malformed(
            "cardinality value must be a nonnegative integer",
        ));
    }
    // The checked value is integral and in the decimal value space. Its
    // lexical sign (if negative) is therefore negative zero only.
    let digits = literal.lexical().trim_start_matches(['+', '-']);
    let whole = digits.split_once('.').map_or(digits, |parts| parts.0);
    Cardinality::try_new(if whole.is_empty() { "0" } else { whole })
        .map_err(|_| MappingError::Malformed("invalid cardinality digits"))
}

pub(crate) struct Decoder<'a, R: RdfRead> {
    pub main: &'a Triple,
    pub reader: &'a R,
    pub budget: Budget<'a>,
}
impl<R: RdfRead> Decoder<'_, R> {
    pub async fn rows(&mut self, pattern: Pattern) -> Result<Vec<Triple>, ReadError<R::Error>> {
        self.budget.query()?;
        let mut cursor = self
            .reader
            .query(pattern.clone(), self.budget.limits.max_term_bytes)
            .await
            .map_err(ReadError::Access)?;
        self.budget.check(0)?;
        // bounded: every retained row is charged to the per-call triple/byte budget.
        let mut rows = Vec::new();
        loop {
            self.budget.check(0)?;
            let next = cursor.next().await.map_err(ReadError::Access)?;
            self.budget.check(0)?;
            let Some(row) = next else { break };
            self.budget.triple(&row)?;
            if !pattern.matches(&row) {
                return Err(MappingError::Malformed("backend returned nonmatching row").into());
            }
            // RDF is a set: identical repeated triples are not distinct-value ambiguity.
            if !rows.contains(&row) {
                rows.push(row);
            }
        }
        Ok(rows)
    }
    /// Pull rows only until the first match; the cursor is dropped unread after it.
    pub async fn contains(&mut self, pattern: Pattern) -> Result<bool, ReadError<R::Error>> {
        self.budget.query()?;
        let mut cursor = self
            .reader
            .query(pattern.clone(), self.budget.limits.max_term_bytes)
            .await
            .map_err(ReadError::Access)?;
        self.budget.check(0)?;
        let next = cursor.next().await.map_err(ReadError::Access)?;
        self.budget.check(0)?;
        let Some(row) = next else { return Ok(false) };
        self.budget.triple(&row)?;
        if !pattern.matches(&row) {
            return Err(MappingError::Malformed("backend returned nonmatching row").into());
        }
        Ok(true)
    }
    pub async fn outgoing(&mut self, node: &Subject) -> Result<Vec<Triple>, ReadError<R::Error>> {
        let mut rows = self
            .rows(Pattern {
                subject: Some(node.clone()),
                ..Pattern::default()
            })
            .await?;
        rows.retain(|row| row != self.main);
        Ok(rows)
    }
    async fn object_property(&mut self, property: &Iri<String>) -> Result<(), ReadError<R::Error>> {
        if matches!(
            self.property_kind(property).await?,
            crate::assertions::PropertyKind::Object
        ) {
            Ok(())
        } else {
            Err(MappingError::PropertyTyping(property.to_string()).into())
        }
    }
    async fn simple_subproperty(&mut self) -> Result<Axiom, ReadError<R::Error>> {
        if matches!(self.main.subject(), Subject::BlankNode(_))
            || matches!(self.main.object(), Term::BlankNode(_))
        {
            let sub = self.property(&term(self.main.subject()), 1).await?;
            let sup = self.property(self.main.object(), 1).await?;
            return Ok(Axiom::sub_object_property_of(
                SubObjectPropertyExpression::Property(sub),
                sup,
            ));
        }
        use crate::assertions::PropertyKind;
        let (Subject::Iri(sub), Term::Iri(sup)) = (self.main.subject(), self.main.object()) else {
            return Err(MappingError::Unsupported("subproperty requires named operands").into());
        };
        self.budget.node(1)?;
        let sub_kind = self.property_kind(sub).await?;
        self.budget.node(1)?;
        let super_kind = self.property_kind(sup).await?;
        match (sub_kind, super_kind) {
            (PropertyKind::Object, PropertyKind::Object) => Ok(Axiom::sub_object_property_of(
                SubObjectPropertyExpression::Property(ObjectPropertyExpression::named(sub.clone())),
                ObjectPropertyExpression::named(sup.clone()),
            )),
            (PropertyKind::Data, PropertyKind::Data) => Ok(Axiom::SubDataPropertyOf {
                sub_property: sub.clone(),
                super_property: sup.clone(),
                annotations: Default::default(),
            }),
            (PropertyKind::Annotation, PropertyKind::Annotation) => {
                Ok(Axiom::SubAnnotationPropertyOf {
                    sub_property: sub.clone(),
                    super_property: sup.clone(),
                    annotations: Default::default(),
                })
            }
            _ => Err(MappingError::PropertyTyping(sup.to_string()).into()),
        }
    }

    async fn named_property_domain_or_range(
        &mut self,
        property: &Iri<String>,
        target: &Term,
        is_domain: bool,
    ) -> Result<Axiom, ReadError<R::Error>> {
        use crate::assertions::PropertyKind;
        self.budget.node(1)?;
        let kind = self.property_kind(property).await?;
        if matches!(kind, PropertyKind::Data) && !is_domain {
            let range = self.data_range(target, 1, &mut Vec::new()).await?;
            return Ok(Axiom::DataPropertyRange {
                property: property.clone(),
                range,
                annotations: Default::default(),
            });
        }
        if matches!(kind, PropertyKind::Annotation) {
            let Term::Iri(target) = target else {
                return Err(
                    MappingError::Unsupported("annotation schema requires a named target").into(),
                );
            };
            self.budget.node(1)?;
            return Ok(if is_domain {
                Axiom::AnnotationPropertyDomain {
                    property: property.clone(),
                    domain: target.clone(),
                    annotations: Default::default(),
                }
            } else {
                Axiom::AnnotationPropertyRange {
                    property: property.clone(),
                    range: target.clone(),
                    annotations: Default::default(),
                }
            });
        }
        let class = self.expression(target.clone(), 1, &mut Vec::new()).await?;
        Ok(if matches!(kind, PropertyKind::Data) {
            Axiom::DataPropertyDomain {
                property: property.clone(),
                domain: class,
                annotations: Default::default(),
            }
        } else {
            object_property_schema(
                ObjectPropertyExpression::named(property.clone()),
                class,
                is_domain,
            )
        })
    }

    /// True when the named resource is a datatype: a built-in OWL 2
    /// datatype, `rdfs:Literal`, or a resource typed `rdfs:Datatype`.
    async fn is_datatype(&mut self, name: &Iri<String>) -> Result<bool, ReadError<R::Error>> {
        if name == &iri(RDFS, "Literal")
            || owl_structural_model::OwlDatatype::from_iri(name).is_some()
        {
            return Ok(true);
        }
        self.contains(Pattern {
            subject: Some(Subject::Iri(name.clone())),
            predicate: Some(iri(RDF, "type")),
            object: Some(Term::Iri(iri(RDFS, "Datatype"))),
        })
        .await
    }

    /// Mapping §3.2.5 Table 16: `x owl:equivalentClass y` is a datatype
    /// definition when `x` is a datatype and an EquivalentClasses axiom over
    /// two class expressions otherwise.
    async fn equivalence(&mut self) -> Result<Axiom, ReadError<R::Error>> {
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

    async fn named_datatype(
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
        let types = self
            .rows(Pattern {
                subject: Some(Subject::Iri(datatype.clone())),
                predicate: Some(iri(RDF, "type")),
                object: None,
            })
            .await?;
        let known = datatype == &iri(RDFS, "Literal")
            || owl_structural_model::OwlDatatype::from_iri(datatype).is_some()
            || types
                .iter()
                .any(|row| row.object() == &Term::Iri(iri(RDFS, "Datatype")));
        if !known
            || types
                .iter()
                .any(|row| row.object() == &Term::Iri(iri(OWL, "Class")))
        {
            return Err(MappingError::DatatypeTyping(datatype.to_string()).into());
        }
        Ok(datatype.clone())
    }

    fn data_range<'a>(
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
            if one(&rows, RDF, "type")? != &Term::Iri(iri(RDFS, "Datatype")) {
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

    async fn data_quantifier(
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

    async fn data_properties(
        &mut self,
        head: &Term,
        depth: usize,
    ) -> Result<Vec<Iri<String>>, ReadError<R::Error>> {
        let mut tail = head.clone();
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
    async fn class_constructor(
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
                let members = self.class_list(list, depth + 1, path).await?;
                let build = if intersection.is_some() {
                    ClassExpression::object_intersection_of
                } else {
                    ClassExpression::object_union_of
                };
                build(members).map_err(|_| {
                    MappingError::Malformed("class list requires at least two operands").into()
                })
            }
            (None, None, Some(inner), None) => Ok(ClassExpression::object_complement_of(
                self.expression(inner.clone(), depth + 1, path).await?,
            )),
            (None, None, None, Some(list)) => {
                let mut tail = list.clone();
                let mut visited = Vec::new();
                let mut members = Vec::new();
                while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
                    self.budget.node(depth + 1)?;
                    members.push(crate::assertions::individual(&member)?);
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
                let types = self
                    .rows(Pattern {
                        subject: Some(Subject::Iri(v.clone())),
                        predicate: Some(iri(RDF, "type")),
                        object: None,
                    })
                    .await?;
                if v == iri(RDFS, "Literal")
                    || owl_structural_model::OwlDatatype::from_iri(&v).is_some()
                    || types
                        .iter()
                        .any(|t| t.object() == &Term::Iri(iri(RDFS, "Datatype")))
                {
                    return Err(MappingError::Malformed("datatype used as class expression").into());
                }
                return Ok(ClassExpression::named(v));
            }
            let node = subject(&value)?;
            if path.contains(&node) {
                return Err(MappingError::Cycle.into());
            }
            path.push(node.clone());
            let rows = self.outgoing(&node).await?;
            if one(&rows, RDF, "type")? == &Term::Iri(iri(RDFS, "Datatype")) {
                return Err(MappingError::Malformed("datatype used as class expression").into());
            }
            if one(&rows, RDF, "type")? == &Term::Iri(iri(OWL, "Class")) {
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
            if one(&rows, RDF, "type")? != &Term::Iri(iri(OWL, "Restriction")) {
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
    async fn next_list_member(
        &mut self,
        tail: &mut Term,
        visited: &mut Vec<Subject>,
    ) -> Result<Option<Term>, ReadError<R::Error>> {
        if *tail == Term::Iri(iri(RDF, "nil")) {
            return Ok(None);
        }
        self.budget.node(1)?;
        let node = subject(tail)?;
        if visited.contains(&node) {
            return Err(MappingError::Cycle.into());
        }
        visited.push(node.clone());
        let rows = self.outgoing(&node).await?;
        allowed(&rows, &[(RDF, "first"), (RDF, "rest")])?;
        let member = one(&rows, RDF, "first")?.clone();
        *tail = one(&rows, RDF, "rest")?.clone();
        Ok(Some(member))
    }

    async fn class_list(
        &mut self,
        list: &Term,
        depth: usize,
        path: &mut Vec<Subject>,
    ) -> Result<Vec<ClassExpression>, ReadError<R::Error>> {
        let mut tail = list.clone();
        let mut visited = Vec::new();
        let mut members = Vec::new();
        while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
            members.push(self.expression(member, depth, path).await?);
        }
        Ok(members)
    }

    async fn all_disjoint_classes(&mut self) -> Result<Axiom, ReadError<R::Error>> {
        let node = self.main.subject();
        if !matches!(node, Subject::BlankNode(_)) {
            return Err(
                MappingError::Malformed("AllDisjointClasses requires a blank descriptor").into(),
            );
        }
        self.budget.node(1)?;
        let rows = self
            .rows(Pattern {
                subject: Some(node.clone()),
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
            if row.predicate() != &iri(RDF, "type") && row.predicate() != &iri(OWL, "members") {
                annotations.push(self.attached_annotation(&row, 1, &mut path).await?);
            }
        }
        Ok(axiom.with_annotations(AxiomAnnotations::new(annotations)))
    }

    async fn chain(&mut self, head: &Term) -> Result<ObjectPropertyChain, ReadError<R::Error>> {
        let mut tail = head.clone();
        // bounded: list cells and resulting source occurrences consume the node budget.
        let mut path = Vec::new();
        let mut members = Vec::new();
        while let Some(member) = self.next_list_member(&mut tail, &mut path).await? {
            members.push(self.property(&member, 1).await?);
        }
        ObjectPropertyChain::try_new(members).map_err(|_| {
            MappingError::Malformed("property chain requires at least two members").into()
        })
    }

    async fn key(&mut self, head: &Term) -> Result<KeyProperties, ReadError<R::Error>> {
        use crate::assertions::PropertyKind;
        let mut tail = head.clone();
        // bounded: the shared list reader charges each cell and each operand is charged below.
        let mut path = Vec::new();
        let mut object = Vec::new();
        let mut data = Vec::new();
        while let Some(member) = self.next_list_member(&mut tail, &mut path).await? {
            if let Term::Iri(property) = member {
                self.budget.node(1)?;
                match self.property_kind(&property).await? {
                    PropertyKind::Object => object.push(ObjectPropertyExpression::named(property)),
                    PropertyKind::Data => data.push(property),
                    PropertyKind::Annotation => {
                        return Err(MappingError::PropertyTyping(property.to_string()).into());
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
fn object_property_schema(
    property: ObjectPropertyExpression,
    class: ClassExpression,
    is_domain: bool,
) -> Axiom {
    if is_domain {
        Axiom::ObjectPropertyDomain {
            property,
            domain: class,
            annotations: Default::default(),
        }
    } else {
        Axiom::ObjectPropertyRange {
            property,
            range: class,
            annotations: Default::default(),
        }
    }
}

pub(crate) fn optional<'a>(
    rows: &'a [Triple],
    ns: &str,
    p: &str,
) -> Result<Option<&'a Term>, MappingError> {
    let predicate = iri(ns, p);
    let mut found = None;
    for row in rows.iter().filter(|t| t.predicate() == &predicate) {
        if found.is_some_and(|v| v != row.object()) {
            return Err(MappingError::Ambiguous(predicate.to_string()));
        }
        found = Some(row.object());
    }
    Ok(found)
}
pub(crate) fn one<'a>(rows: &'a [Triple], ns: &str, p: &str) -> Result<&'a Term, MappingError> {
    optional(rows, ns, p)?.ok_or(MappingError::Malformed("required mapping triple missing"))
}
pub(crate) fn allowed(rows: &[Triple], predicates: &[(&str, &str)]) -> Result<(), MappingError> {
    for row in rows {
        if !predicates
            .iter()
            .any(|(ns, p)| row.predicate() == &iri(ns, p))
        {
            return Err(MappingError::Unsupported("predicate on structural node"));
        }
    }
    Ok(())
}
/// Reverse one explicit main triple from a selected RDF graph.
///
/// This is an axiom-local supported subset, not the W3C ontology-loading phases.
/// Object restrictions and chains require explicit owl:ObjectProperty declarations for named
/// properties and refuse missing/conflicting data-property typing. Supply such
/// context separately: forward expression mapping does not invent declarations.
/// Literal-valued restrictions require an explicit owl:DatatypeProperty declaration.
/// The root must actually occur in the graph. No duplicate unannotated axiom is
/// emitted when a matching owl:Axiom descriptor exists. Multiple matching
/// descriptors are ambiguous and rejected. Positive class/object/data assertions
/// on named or anonymous individuals require explicit unconflicted class/property typing.
/// Inverse object assertion syntax maps back to a canonical named assertion with
/// swapped endpoints, since RDF erases that syntactic distinction. Declaration
/// type objects remain declarations. Supported restrictions, property chains and
/// recursively nested annotations share the same bounds.
pub async fn read_axiom<R: RdfRead>(
    root: &Triple,
    graph: &R,
    limits: &Limits,
    cancellation: &CancellationToken,
) -> Result<Axiom, ReadError<R::Error>> {
    let mut decoder = Decoder {
        main: root,
        reader: graph,
        budget: Budget::new(limits, cancellation)?,
    };
    decoder.budget.triple(root)?;
    let exists = decoder
        .contains(Pattern {
            subject: Some(root.subject().clone()),
            predicate: Some(root.predicate().clone()),
            object: Some(root.object().clone()),
        })
        .await?;
    if !exists {
        return Err(MappingError::Malformed("main triple missing from graph").into());
    }
    if root.predicate() == &iri(RDF, "type")
        && root.object() == &Term::Iri(iri(OWL, "NegativePropertyAssertion"))
    {
        return decoder.negative_assertion().await;
    }
    if root.predicate() == &iri(RDF, "type")
        && root.object() == &Term::Iri(iri(OWL, "AllDisjointClasses"))
    {
        return decoder.all_disjoint_classes().await;
    }
    let axiom = if root.predicate() == &iri(OWL, "disjointWith") {
        let left = decoder
            .expression(term(root.subject()), 1, &mut Vec::new())
            .await?;
        let right = decoder
            .expression(root.object().clone(), 1, &mut Vec::new())
            .await?;
        Axiom::disjoint_classes(vec![left, right])
            .map_err(|_| MappingError::Malformed("disjointWith requires distinct classes"))?
    } else if root.predicate() == &iri(OWL, "disjointUnionOf") {
        let Subject::Iri(class) = root.subject() else {
            return Err(MappingError::Malformed("disjointUnionOf requires a named class").into());
        };
        decoder
            .expression(term(root.subject()), 1, &mut Vec::new())
            .await?;
        let members = decoder
            .class_list(root.object(), 1, &mut Vec::new())
            .await?;
        Axiom::disjoint_union(class.clone(), members)
            .map_err(|_| MappingError::Malformed("class list requires at least two operands"))?
    } else if root.predicate() == &iri(RDFS, "subClassOf") {
        let sub = decoder
            .expression(term(root.subject()), 1, &mut Vec::new())
            .await?;
        let sup = decoder
            .expression(root.object().clone(), 1, &mut Vec::new())
            .await?;
        Axiom::sub_class_of(sub, sup)
    } else if root.predicate() == &iri(RDFS, "subPropertyOf") {
        decoder.simple_subproperty().await?
    } else if root.predicate() == &iri(OWL, "propertyChainAxiom") {
        let sup = decoder.property(&term(root.subject()), 1).await?;
        let chain = decoder.chain(root.object()).await?;
        Axiom::sub_object_property_of(SubObjectPropertyExpression::Chain(chain), sup)
    } else if root.predicate() == &iri(OWL, "equivalentClass") {
        decoder.equivalence().await?
    } else if root.predicate() == &iri(OWL, "hasKey") {
        let class = decoder
            .expression(term(root.subject()), 1, &mut Vec::new())
            .await?;
        let properties = decoder.key(root.object()).await?;
        Axiom::HasKey {
            class,
            properties,
            annotations: Default::default(),
        }
    } else if root.predicate() == &iri(RDFS, "domain") || root.predicate() == &iri(RDFS, "range") {
        let is_domain = root.predicate() == &iri(RDFS, "domain");
        if let Subject::Iri(property) = root.subject() {
            decoder
                .named_property_domain_or_range(property, root.object(), is_domain)
                .await?
        } else {
            let property = decoder.property(&term(root.subject()), 1).await?;
            let class = decoder
                .expression(root.object().clone(), 1, &mut Vec::new())
                .await?;
            object_property_schema(property, class, is_domain)
        }
    } else if root.predicate() == &iri(RDF, "type") {
        let class = match root.object() {
            Term::Iri(value) => crate::assertions::characteristic_type(value),
            _ => None,
        };
        if let Some(class) = class {
            if let Subject::Iri(name) = root.subject() {
                decoder.named_property_characteristic(name, class).await?
            } else {
                let property = decoder.property(&term(root.subject()), 1).await?;
                crate::assertions::object_property_characteristic(property, class)?
            }
        } else {
            if let Term::Iri(value) = root.object()
                && let Some(kind) = crate::assertions::declaration_kind(value)
            {
                let Subject::Iri(name) = root.subject() else {
                    return Err(MappingError::Malformed("declaration requires named entity").into());
                };
                Axiom::declaration(Entity::new(kind, name.clone()))
            } else {
                decoder.positive_assertion(root).await?
            }
        }
    } else {
        decoder.positive_assertion(root).await?
    };
    let annotations = decoder
        .annotations(root, "Axiom", 1, &mut Vec::new())
        .await?;
    Ok(axiom.with_annotations(annotations))
}
