//! Boolean class constructors and enumerations (Mapping Tables 13, 15, 18).
use super::{Decoder, allowed, optional};
use crate::DeclarationLookup;
use crate::Row;
use crate::encode::name;
use crate::encode::{OWL, RDF, iri, term};
use crate::{MappingError, RdfRead, ReadError};
use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, ClassExpression, EntityKind};
use rdf_structural_model::{Subject, Term};

/// The predicate of one class constructor: `owl:intersectionOf`,
/// `owl:unionOf`, `owl:complementOf` or `owl:oneOf`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClassConstructor {
    Intersection,
    Union,
    Complement,
    Enumeration,
}

impl ClassConstructor {
    const ALL: [Self; 4] = [
        Self::Intersection,
        Self::Union,
        Self::Complement,
        Self::Enumeration,
    ];

    fn local(self) -> &'static str {
        match self {
            Self::Intersection => "intersectionOf",
            Self::Union => "unionOf",
            Self::Complement => "complementOf",
            Self::Enumeration => "oneOf",
        }
    }

    /// The constructor whose predicate is `predicate`, if any.
    pub(crate) fn of(predicate: &Iri<String>) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|constructor| predicate == name(OWL, constructor.local()))
    }
}

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    /// Table 13 (with Table 15): the class expression of a blank
    /// `owl:Class` node, from its retained outgoing edges.
    pub(super) async fn class_constructor(
        &mut self,
        rows: &[Row<'_>],
        depth: usize,
        path: &mut Vec<Subject>,
    ) -> Result<ClassExpression, ReadError<R::Error, D::Error>> {
        let mut permitted = vec![(RDF, "type")];
        permitted.extend(ClassConstructor::ALL.map(|constructor| (OWL, constructor.local())));
        allowed(rows, &permitted)?;
        let mut found = None;
        for constructor in ClassConstructor::ALL {
            if let Some(operand) = optional(rows, OWL, constructor.local())?
                && found.replace((constructor, operand)).is_some()
            {
                return Err(
                    MappingError::Malformed("exactly one class constructor required").into(),
                );
            }
        }
        let Some((constructor, operand)) = found else {
            return Err(MappingError::Malformed("exactly one class constructor required").into());
        };
        self.constructed(constructor, operand, depth, path).await
    }

    /// The class expression `constructor` builds from `operand`. Per
    /// Tables 15 and 18 (OWL 1 DL compatibility), an empty intersection is
    /// `owl:Thing`, an empty union or enumeration `owl:Nothing`, and a
    /// one-element intersection or union is its operand.
    pub(super) async fn constructed(
        &mut self,
        constructor: ClassConstructor,
        operand: &Term,
        depth: usize,
        path: &mut Vec<Subject>,
    ) -> Result<ClassExpression, ReadError<R::Error, D::Error>> {
        match constructor {
            ClassConstructor::Intersection | ClassConstructor::Union => {
                let mut members = self.class_list(operand, depth + 1, path).await?;
                let intersection = constructor == ClassConstructor::Intersection;
                match members.len() {
                    0 if intersection => Ok(ClassExpression::named(iri(OWL, "Thing"))),
                    0 => Ok(ClassExpression::named(iri(OWL, "Nothing"))),
                    1 => Ok(members.remove(0)),
                    _ if intersection => {
                        ClassExpression::object_intersection_of(members).map_err(|_| {
                            MappingError::Malformed("duplicate intersection operands").into()
                        })
                    }
                    _ => ClassExpression::object_union_of(members)
                        .map_err(|_| MappingError::Malformed("duplicate union operands").into()),
                }
            }
            ClassConstructor::Complement => Ok(ClassExpression::object_complement_of(
                self.expression(operand.clone(), depth + 1, path).await?,
            )),
            ClassConstructor::Enumeration => {
                let mut tail = operand.clone();
                // bounded: each list cell and its member are charged to the node budget.
                let mut visited = Vec::new();
                let mut members = Vec::new();
                while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
                    self.budget.node(depth + 1)?;
                    members.push(crate::assertions::individual(&member)?);
                }
                if members.is_empty() {
                    return Ok(ClassExpression::named(iri(OWL, "Nothing")));
                }
                ClassExpression::object_one_of(members).map_err(|_| {
                    MappingError::Malformed("duplicate enumeration individuals").into()
                })
            }
        }
    }

    /// Table 18 (OWL 1 DL compatibility): a class constructor on a declared
    /// named class `*:x` is `EquivalentClasses(CE(*:x) constructed)`.
    pub(super) async fn named_class_construction(
        &mut self,
        constructor: ClassConstructor,
    ) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        let root = self.main;
        let Subject::Iri(class) = root.subject() else {
            return Err(MappingError::Malformed("class constructor on a non-class node").into());
        };
        if !self.is_declared(class, EntityKind::Class).await? {
            return Err(MappingError::Malformed(
                "OWL 1 class constructor requires an owl:Class declaration of its subject",
            )
            .into());
        }
        let named = self
            .expression(term(root.subject()), 1, &mut Vec::new())
            .await?;
        let constructed = self
            .constructed(constructor, root.object(), 1, &mut Vec::new())
            .await?;
        Axiom::equivalent_classes(vec![named, constructed]).map_err(|_| {
            MappingError::Malformed("class constructor equates a class with itself").into()
        })
    }
}
