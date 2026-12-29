//! Recursive class expressions.
//!
//! [`Decoder::expression`] is entered once per level of nesting, so what it
//! keeps on the stack counts for every level. A node is therefore read in two
//! steps: a function that does not recurse finds its [`ClassShape`], and only
//! then are the operands read.
use super::class_shape::ClassShape;
use super::{Decoder, one};
use crate::DeclarationLookup;
use crate::bounded::ReadFuture;
use crate::encode::name;
use crate::encode::{OWL, RDF, RDFS, subject};
use crate::{MappingError, RdfRead, ReadError, Row};
use iri_rfc3987::Iri;
use owl_structural_model::{ClassExpression, EntityKind, OwlDatatype, VocabularyTerm};
use rdf_structural_model::{Subject, Term};

/// What the type of a blank node says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Described {
    /// `owl:Class`: a constructor of Table 13.
    Class,
    /// `owl:Restriction`, or a node of another type, which is refused.
    Restriction,
}

impl Described {
    fn of(rows: &[Row<'_>]) -> Result<Self, MappingError> {
        let class = one(rows, RDF, "type")?;
        if class == name(RDFS, "Datatype") {
            return Err(MappingError::Malformed("datatype used as class expression"));
        }
        Ok(if class == name(OWL, "Class") {
            Self::Class
        } else {
            Self::Restriction
        })
    }
}

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    pub(crate) fn expression<'a>(
        &'a mut self,
        value: Term,
        depth: usize,
        path: &'a mut Vec<Subject>,
    ) -> ReadFuture<'a, ClassExpression, R::Error, D::Error> {
        Box::pin(async move {
            self.budget.node(depth)?;
            if let Term::Iri(class) = value {
                return self.named_class(class).await;
            }
            let node = subject(&value)?;
            if path.contains(&node) {
                return Err(MappingError::Cycle.into());
            }
            // bounded: the class expression recursion path holds one node per nesting level;
            // `budget.node(depth)` refuses depth beyond the limit.
            path.push(node.clone());
            let shape = self.class_shape(&node, depth).await?;
            let expression = self.class_of(shape, depth, path).await?;
            path.pop();
            Ok(expression)
        })
    }

    /// What `node` states. Its rows are gone from the stack and from memory
    /// before its operands are read. Boxed, because `expression` would
    /// otherwise hold the future on the stack at every level.
    fn class_shape<'a>(
        &'a mut self,
        node: &'a Subject,
        depth: usize,
    ) -> ReadFuture<'a, ClassShape, R::Error, D::Error> {
        Box::pin(async move {
            let before = self.budget.spent();
            let rows = self.structure(node).await?;
            let shape = match Described::of(&rows)? {
                Described::Class => self.constructor_shape(&rows, depth).await?,
                Described::Restriction => self.restriction_shape(&rows, depth).await?,
            };
            self.budget.give_back_rows_to(before);
            Ok(shape)
        })
    }

    /// The class expression of `shape`, with its operands.
    pub(super) async fn class_of(
        &mut self,
        shape: ClassShape,
        depth: usize,
        path: &mut Vec<Subject>,
    ) -> Result<ClassExpression, ReadError<R::Error, D::Error>> {
        match shape {
            ClassShape::Complete(expression) => Ok(expression),
            ClassShape::Joined { join, list } => {
                let members = self.class_list(&list, depth + 1, path).await?;
                Ok(join.of(members)?)
            }
            ClassShape::Around { around, operand } => {
                let operand = self.expression(operand, depth + 1, path).await?;
                Ok(around.class(operand))
            }
        }
    }

    async fn named_class(
        &mut self,
        class: Iri<String>,
    ) -> Result<ClassExpression, ReadError<R::Error, D::Error>> {
        if class == name(RDFS, "Literal")
            || OwlDatatype::from_iri(&class).is_some()
            || self.is_declared(&class, EntityKind::Datatype).await?
        {
            return Err(MappingError::Malformed("datatype used as class expression").into());
        }
        Ok(ClassExpression::named(class))
    }
}
