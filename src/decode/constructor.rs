//! Boolean class constructors and enumerations (Mapping Tables 13, 15, 18).
use super::class_shape::{Around, ClassShape, Join};
use super::{Decoder, allowed, optional};
use crate::DeclarationLookup;
use crate::Row;
use crate::encode::name;
use crate::encode::{OWL, RDF, iri, term};
use crate::{MappingError, RdfRead, ReadError};
use hashbrown::HashSet;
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

    /// The one constructor that `rows` state, with its operand.
    fn stated<'r>(rows: &'r [Row<'_>]) -> Result<(Self, &'r Term), MappingError> {
        const ONE: MappingError = MappingError::Malformed("exactly one class constructor required");
        let mut permitted = vec![(RDF, "type")];
        permitted.extend(Self::ALL.map(|constructor| (OWL, constructor.local())));
        allowed(rows, &permitted)?;
        let mut found = None;
        for constructor in Self::ALL {
            if let Some(operand) = optional(rows, OWL, constructor.local())?
                && found.replace((constructor, operand)).is_some()
            {
                return Err(ONE);
            }
        }
        found.ok_or(ONE)
    }
}

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    /// Table 13 (with Table 15): what the blank `owl:Class` node of `rows`
    /// states.
    pub(super) async fn constructor_shape(
        &mut self,
        rows: &[Row<'_>],
        depth: usize,
    ) -> Result<ClassShape, ReadError<R::Error, D::Error>> {
        let (constructor, operand) = ClassConstructor::stated(rows)?;
        self.constructed(constructor, operand, depth).await
    }

    /// What `constructor` builds from `operand`.
    async fn constructed(
        &mut self,
        constructor: ClassConstructor,
        operand: &Term,
        depth: usize,
    ) -> Result<ClassShape, ReadError<R::Error, D::Error>> {
        Ok(match constructor {
            ClassConstructor::Intersection => ClassShape::Joined {
                join: Join::Intersection,
                list: operand.clone(),
            },
            ClassConstructor::Union => ClassShape::Joined {
                join: Join::Union,
                list: operand.clone(),
            },
            ClassConstructor::Complement => ClassShape::Around {
                around: Around::Complement,
                operand: operand.clone(),
            },
            ClassConstructor::Enumeration => {
                ClassShape::Complete(self.class_enumeration(operand, depth).await?)
            }
        })
    }

    /// The individuals of `owl:oneOf`. Per Table 18, none are `owl:Nothing`.
    async fn class_enumeration(
        &mut self,
        list: &Term,
        depth: usize,
    ) -> Result<ClassExpression, ReadError<R::Error, D::Error>> {
        let mut tail = list.clone();
        // bounded: each list cell and its member are charged to the budget.
        let mut visited = HashSet::new();
        let mut members = Vec::new();
        while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
            self.budget.node(depth + 1)?;
            members.push(crate::assertions::individual(&member)?);
        }
        if members.is_empty() {
            return Ok(ClassExpression::named(iri(OWL, "Nothing")));
        }
        ClassExpression::object_one_of(members)
            .map_err(|_| MappingError::Malformed("duplicate enumeration individuals").into())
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
        let shape = self.constructed(constructor, root.object(), 1).await?;
        let constructed = self.class_of(shape, 1, &mut Vec::new()).await?;
        Axiom::equivalent_classes(vec![named, constructed]).map_err(|_| {
            MappingError::Malformed("class constructor equates a class with itself").into()
        })
    }
}
