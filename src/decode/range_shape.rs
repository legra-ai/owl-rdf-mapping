//! What the node of a compound data range states (Mapping Tables 12 and 14).
use super::{Decoder, allowed, one, optional};
use crate::DeclarationLookup;
use crate::bounded::ReadFuture;
use crate::encode::name;
use crate::encode::{OWL, RDF, RDFS};
use crate::{MappingError, RdfRead, ReadError, Row};
use hashbrown::HashSet;
use owl_structural_model::{DataRange, FacetRestriction};
use rdf_structural_model::{Subject, Term};

/// A data range whose operands are still to be read.
pub(super) enum RangeShape {
    /// No operand is a data range that can nest.
    Complete(DataRange),
    Complement(Term),
    /// An intersection or union of the members of `list`.
    Joined {
        join: Join,
        list: Term,
    },
}

impl Join {
    pub(super) fn of(self, members: Vec<DataRange>) -> Result<DataRange, MappingError> {
        match self {
            Self::Intersection => DataRange::data_intersection_of(members),
            Self::Union => DataRange::data_union_of(members),
        }
        .map_err(|_| MappingError::Malformed("data range requires at least two operands"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Join {
    Intersection,
    Union,
}

/// The one operator of a data range node, with its operands.
#[derive(Debug, Clone, Copy)]
enum Description<'r> {
    /// An `owl:DataRange` node of OWL 1.
    Owl1,
    Intersection(&'r Term),
    Union(&'r Term),
    Complement(&'r Term),
    Enumeration(&'r Term),
    Facets {
        base: &'r Term,
        list: &'r Term,
    },
}

impl<'r> Description<'r> {
    fn of(rows: &'r [Row<'_>]) -> Result<Self, MappingError> {
        allowed(
            rows,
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
        let class = one(rows, RDF, "type")?;
        if class == name(OWL, "DataRange") {
            return Ok(Self::Owl1);
        }
        if class != name(RDFS, "Datatype") {
            return Err(MappingError::Malformed(
                "compound range requires rdfs:Datatype",
            ));
        }
        match (
            optional(rows, OWL, "intersectionOf")?,
            optional(rows, OWL, "unionOf")?,
            optional(rows, OWL, "datatypeComplementOf")?,
            optional(rows, OWL, "oneOf")?,
            optional(rows, OWL, "onDatatype")?,
            optional(rows, OWL, "withRestrictions")?,
        ) {
            (Some(list), None, None, None, None, None) => Ok(Self::Intersection(list)),
            (None, Some(list), None, None, None, None) => Ok(Self::Union(list)),
            (None, None, Some(inner), None, None, None) => Ok(Self::Complement(inner)),
            (None, None, None, Some(list), None, None) => Ok(Self::Enumeration(list)),
            (None, None, None, None, Some(base), Some(list)) => Ok(Self::Facets { base, list }),
            _ => Err(MappingError::Malformed(
                "exactly one data range operator required",
            )),
        }
    }
}

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    /// What the data range `node` states. Boxed, because `data_range` would
    /// otherwise hold the future on the stack at every level.
    pub(super) fn range_shape<'a>(
        &'a mut self,
        node: &'a Subject,
        depth: usize,
    ) -> ReadFuture<'a, RangeShape, R::Error, D::Error> {
        Box::pin(async move {
            let before = self.budget.spent();
            let rows = self.structure(node).await?;
            let shape = match Description::of(&rows)? {
                Description::Owl1 => {
                    RangeShape::Complete(self.owl1_data_range(&rows, depth).await?)
                }
                Description::Intersection(list) => RangeShape::Joined {
                    join: Join::Intersection,
                    list: list.clone(),
                },
                Description::Union(list) => RangeShape::Joined {
                    join: Join::Union,
                    list: list.clone(),
                },
                Description::Complement(operand) => RangeShape::Complement(operand.clone()),
                Description::Enumeration(list) => {
                    RangeShape::Complete(self.data_enumeration(list, depth).await?)
                }
                Description::Facets { base, list } => {
                    RangeShape::Complete(self.datatype_restriction(base, list, depth).await?)
                }
            };
            self.budget.give_back_rows_to(before);
            Ok(shape)
        })
    }

    async fn data_enumeration(
        &mut self,
        list: &Term,
        depth: usize,
    ) -> Result<DataRange, ReadError<R::Error, D::Error>> {
        DataRange::data_one_of(self.literal_list(list, depth).await?).map_err(|_| {
            MappingError::Malformed("data enumeration requires at least one literal").into()
        })
    }

    /// `owl:onDatatype` with the facets of `owl:withRestrictions`.
    async fn datatype_restriction(
        &mut self,
        base: &Term,
        list: &Term,
        depth: usize,
    ) -> Result<DataRange, ReadError<R::Error, D::Error>> {
        let datatype = self.named_datatype(base, depth + 1).await?;
        let mut tail = list.clone();
        // bounded: each list cell and its member are charged to the budget.
        let mut visited = HashSet::new();
        let mut restrictions = Vec::new();
        while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
            self.budget.node(depth + 1)?;
            let Term::BlankNode(facet) = member else {
                return Err(MappingError::Malformed("facet descriptor must be blank").into());
            };
            let rows = self.structure(&Subject::BlankNode(facet)).await?;
            let [statement] = rows.as_slice() else {
                return Err(
                    MappingError::Malformed("facet descriptor requires one statement").into(),
                );
            };
            let Term::Literal(value) = statement.object() else {
                return Err(MappingError::Malformed("facet value must be literal").into());
            };
            crate::preflight::check_literal(value)?;
            restrictions.push(FacetRestriction::new(
                statement.predicate().clone(),
                value.clone(),
            ));
        }
        DataRange::datatype_restriction(datatype, restrictions).map_err(|_| {
            MappingError::Malformed("datatype restriction requires at least one facet").into()
        })
    }
}
