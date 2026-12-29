//! Class expressions and data ranges, emitted depth-first into the sink.
//!
//! [`Encoder::expression`] and [`Encoder::data_range`] are entered once per
//! level of nesting, so what they keep on the stack counts for every level.
//! They leave the statements of a node to functions that do not recurse:
//! [`super::open`] writes a node up to the operand that nests.
use owl_structural_model::{ClassExpression, DataRange};
use rdf_structural_model::Term;

use super::encoder::Encoder;
use super::open::{Open, Operand};
use super::terms::{OWL, RDF, iri};
use super::vocabulary::term;
use crate::bounded::ReadFuture;
use crate::{ReadError, TripleSink};
use std::convert::Infallible;

impl<S: TripleSink> Encoder<'_, S> {
    pub(super) fn expression<'a>(
        &'a mut self,
        expression: &'a ClassExpression,
        depth: usize,
    ) -> ReadFuture<'a, Term, S::Error, Infallible> {
        Box::pin(async move {
            let open = self.open_class(expression, depth).await?;
            self.close(open, depth).await
        })
    }

    pub(super) fn data_range<'a>(
        &'a mut self,
        range: &'a DataRange,
        depth: usize,
    ) -> ReadFuture<'a, Term, S::Error, Infallible> {
        Box::pin(async move {
            let open = self.open_range(range, depth).await?;
            self.close(open, depth).await
        })
    }

    /// Write the operand that `open` still lacks, and the edge to it.
    async fn close(&mut self, open: Open<'_>, depth: usize) -> Result<Term, ReadError<S::Error>> {
        let (node, predicate, operand) = match open {
            Open::Complete(term) => return Ok(term),
            Open::Lacks {
                node,
                predicate,
                operand,
            } => (node, predicate, operand),
        };
        let operand = match operand {
            Operand::Class(class) => self.expression(class, depth + 1).await?,
            Operand::Classes(classes) => self.class_list(classes, depth + 1).await?,
            Operand::Range(range) => self.data_range(range, depth + 1).await?,
            Operand::Ranges(ranges) => self.range_list(ranges, depth + 1).await?,
        };
        self.edge(&node, OWL, predicate, operand).await?;
        Ok(term(&node))
    }

    pub(super) fn class_list<'a>(
        &'a mut self,
        classes: &'a [ClassExpression],
        depth: usize,
    ) -> ReadFuture<'a, Term, S::Error, Infallible> {
        Box::pin(async move {
            let mut list = Term::Iri(iri(RDF, "nil"));
            for class in classes.iter().rev() {
                let cell = self.blank(depth)?;
                let member = self.expression(class, depth).await?;
                list = self.list_cell(&cell, member, list).await?;
            }
            Ok(list)
        })
    }

    fn range_list<'a>(
        &'a mut self,
        ranges: &'a [DataRange],
        depth: usize,
    ) -> ReadFuture<'a, Term, S::Error, Infallible> {
        Box::pin(async move {
            let mut list = Term::Iri(iri(RDF, "nil"));
            for range in ranges.iter().rev() {
                let cell = self.blank(depth)?;
                let member = self.data_range(range, depth).await?;
                list = self.list_cell(&cell, member, list).await?;
            }
            Ok(list)
        })
    }
}
