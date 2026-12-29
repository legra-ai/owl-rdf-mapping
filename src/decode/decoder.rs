//! Graph access for one rooted decoding: bounded row reads and probes.
//!
//! Decoding retains at most one structural node's complete outgoing edge set
//! at a time per nesting level: the mapping refuses unknown predicates and
//! requires exactly one value for structural fields, so a node can only be
//! judged once all of its edges are known. Membership questions (typing,
//! descriptor discovery) stream instead and retain nothing.
use crate::{DeclarationLookup, DeclaredKinds};
use iri_rfc3987::Iri;
use owl_structural_model::EntityKind;
use rdf_structural_model::{Subject, Term};

use super::rows::DistinctRows;
use crate::budget::Budget;
use crate::consumption::Recording;
use crate::encode::{OWL, iri_ref};
use crate::{MappingError, Pattern, RdfRead, ReadError, Row, TripleCursor};

pub(crate) struct Decoder<'a, R: RdfRead, D> {
    pub main: &'a Row<'a>,
    pub reader: &'a R,
    /// Declarations made outside the selected graph.
    pub declarations: &'a D,
    pub budget: Budget<'a>,
    /// The rows the graph records for the item being decoded, when it
    /// records any: a rooted read ([`crate::read_axiom`]) has none.
    pub recording: Option<&'a dyn Recording>,
}

/// An open graph-scoped cursor whose every row is checked and charged.
pub(super) struct RowStream<'a, 'p, R: RdfRead + 'a> {
    cursor: R::Cursor<'a>,
    pattern: Pattern<'p>,
}

impl<'a, R: RdfRead> RowStream<'a, '_, R> {
    /// Pull the next matching row, charging it to `budget` before returning it.
    pub(super) async fn next<L>(
        &mut self,
        budget: &mut Budget<'_>,
    ) -> Result<Option<Row<'a>>, ReadError<R::Error, L>> {
        budget.check(0)?;
        let next = self.cursor.next().await.map_err(ReadError::Access)?;
        budget.check(0)?;
        let Some(row) = next else { return Ok(None) };
        budget.triple(&row)?;
        if !self.pattern.admits(&row) {
            return Err(MappingError::Malformed("backend returned nonmatching row").into());
        }
        Ok(Some(row))
    }
}

impl<'a, R: RdfRead, D: DeclarationLookup> Decoder<'a, R, D> {
    /// Open a lazy cursor.
    pub(super) async fn stream<'p>(
        &mut self,
        pattern: Pattern<'p>,
    ) -> Result<RowStream<'a, 'p, R>, ReadError<R::Error, D::Error>> {
        self.budget.check(0)?;
        let reader: &'a R = self.reader;
        let cursor = reader
            .query(pattern, self.budget.largest_term())
            .await
            .map_err(ReadError::Access)?;
        self.budget.check(0)?;
        Ok(RowStream { cursor, pattern })
    }

    /// The descriptors that may annotate a triple of `source` with the
    /// object `target`.
    pub(super) async fn annotations_of<'p>(
        &mut self,
        source: &'p Term,
        target: &Term,
    ) -> Result<RowStream<'a, 'p, R>, ReadError<R::Error, D::Error>> {
        self.budget.check(0)?;
        let reader: &'a R = self.reader;
        let cursor = reader
            .annotations_of(source, target, self.budget.largest_term())
            .await
            .map_err(ReadError::Access)?;
        self.budget.check(0)?;
        let pattern = Pattern {
            subject: None,
            predicate: Some(iri_ref(OWL, "annotatedSource")),
            object: Some(source),
        };
        Ok(RowStream { cursor, pattern })
    }

    pub(crate) async fn rows(
        &mut self,
        pattern: Pattern<'_>,
    ) -> Result<Vec<Row<'a>>, ReadError<R::Error, D::Error>> {
        let mut stream = self.stream(pattern).await?;
        let mut rows = DistinctRows::default();
        while let Some(row) = stream.next(&mut self.budget).await? {
            rows.insert(row);
        }
        Ok(rows.into_vec())
    }

    /// Pull rows only until the first match; the cursor is dropped unread after it.
    pub(crate) async fn contains(
        &mut self,
        pattern: Pattern<'_>,
    ) -> Result<bool, ReadError<R::Error, D::Error>> {
        let before = self.budget.spent();
        let mut stream = self.stream(pattern).await?;
        let found = stream.next(&mut self.budget).await?.is_some();
        self.budget.give_back_rows_to(before);
        Ok(found)
    }

    /// Whether `entity` is declared as `kind`; see [`Self::declared_as`].
    pub(crate) async fn is_declared(
        &mut self,
        entity: &Iri<String>,
        kind: EntityKind,
    ) -> Result<bool, ReadError<R::Error, D::Error>> {
        let wanted = DeclaredKinds::empty().with(kind);
        Ok(self.declared_as(entity, wanted).await?.contains(kind))
    }

    /// Which of the `wanted` kinds `entity` is declared as, without
    /// retaining its types. The built-in entities are implicitly declared
    /// (Structural Specification §5.8, Table 5). The caller's declaration
    /// lookup, which also covers declarations made outside the graph, is
    /// asked once for every kind; the graph is probed only for a kind the
    /// lookup does not hold and does not cover: its declaration type, then
    /// the OWL 1 types of Mapping Table 6 that imply it.
    pub(crate) async fn declared_as(
        &mut self,
        entity: &Iri<String>,
        wanted: DeclaredKinds,
    ) -> Result<DeclaredKinds, ReadError<R::Error, D::Error>> {
        let mut found = crate::reserved::BuiltinEntity::kind(entity)
            .map_or(DeclaredKinds::empty(), |kind| {
                DeclaredKinds::empty().with(kind)
            })
            .intersection(wanted);
        if found == wanted {
            return Ok(found);
        }
        self.budget.check(0)?;
        let external = self
            .declarations
            .declared_kinds(entity)
            .await
            .map_err(ReadError::Declarations)?;
        self.budget.check(0)?;
        found = found.union(external.intersection(wanted));
        if found == wanted || self.declarations.covers_graph() {
            return Ok(found);
        }
        let subject = Subject::Iri(entity.clone());
        for kind in wanted.difference(found).kinds() {
            let declaration = crate::assertions::declaration_type(kind);
            let implying = crate::reserved::ImpliedDeclaration::types(kind);
            for class in std::iter::once(declaration).chain(implying) {
                let typed = self
                    .contains(Pattern {
                        subject: Some(&subject),
                        predicate: Some(crate::encode::iri_ref(crate::encode::RDF, "type")),
                        object: Some(class),
                    })
                    .await?;
                if typed {
                    found = found.with(kind);
                    break;
                }
            }
        }
        Ok(found)
    }

    /// [`Self::outgoing`] of a node that the axiom contains, first noted as
    /// such.
    pub(super) async fn structure(
        &mut self,
        node: &Subject,
    ) -> Result<Vec<Row<'a>>, ReadError<R::Error, D::Error>> {
        self.budget.expand(node)?;
        self.outgoing(node).await
    }

    /// The complete outgoing edge set of one structural node, minus the root
    /// and minus the node's own axioms (Table 16: a blank class expression
    /// may be the subject of `rdfs:subClassOf`, `owl:disjointWith`, ...),
    /// which are separate main triples. The OWL 1 DL redundant types of
    /// Mapping Table 5 are dropped.
    pub(crate) async fn outgoing(
        &mut self,
        node: &Subject,
    ) -> Result<Vec<Row<'a>>, ReadError<R::Error, D::Error>> {
        let mut rows = self
            .rows(Pattern {
                subject: Some(node),
                ..Pattern::default()
            })
            .await?;
        rows.retain(|row| row != self.main && !crate::encode::axiom_predicate(row.predicate()));
        crate::redundant::RedundantType::prune(&mut rows);
        Ok(rows)
    }
}
