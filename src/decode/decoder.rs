//! Graph access for one rooted decoding: bounded row reads and probes.
//!
//! Decoding retains at most one structural node's complete outgoing edge set
//! at a time per nesting level: the mapping refuses unknown predicates and
//! requires exactly one value for structural fields, so a node can only be
//! judged once all of its edges are known. Membership questions (typing,
//! descriptor discovery) stream instead and retain nothing.
use crate::DeclarationLookup;
use iri_rfc3987::Iri;
use rdf_structural_model::{Subject, Term, Triple};

use crate::bounded::Budget;
use crate::{MappingError, Pattern, RdfRead, ReadError, TripleCursor};

pub(crate) struct Decoder<'a, R: RdfRead, D> {
    pub main: &'a Triple,
    pub reader: &'a R,
    /// Declarations made outside the selected graph.
    pub declarations: &'a D,
    pub budget: Budget<'a>,
}

/// An open graph-scoped cursor whose every row is checked and charged.
pub(super) struct RowStream<'a, 'p, R: RdfRead + 'a> {
    cursor: R::Cursor<'a>,
    pattern: Pattern<'p>,
}

impl<'a, R: RdfRead> RowStream<'a, '_, R> {
    /// Pull the next matching row, charging it to `budget` before returning it.
    pub(super) async fn next(
        &mut self,
        budget: &mut Budget<'_>,
    ) -> Result<Option<Triple>, ReadError<R::Error>> {
        budget.check(0)?;
        let next = self.cursor.next().await.map_err(ReadError::Access)?;
        budget.check(0)?;
        let Some(row) = next else { return Ok(None) };
        budget.triple(&row)?;
        if !self.pattern.matches(&row) {
            return Err(MappingError::Malformed("backend returned nonmatching row").into());
        }
        Ok(Some(row))
    }
}

impl<'a, R: RdfRead, D: DeclarationLookup<R::Error>> Decoder<'a, R, D> {
    /// Open a lazy cursor; the query is charged to the budget.
    pub(super) async fn stream<'p>(
        &mut self,
        pattern: Pattern<'p>,
    ) -> Result<RowStream<'a, 'p, R>, ReadError<R::Error>> {
        self.budget.query()?;
        let reader: &'a R = self.reader;
        let cursor = reader
            .query(pattern, self.budget.limits.max_term_bytes)
            .await
            .map_err(ReadError::Access)?;
        self.budget.check(0)?;
        Ok(RowStream { cursor, pattern })
    }

    pub(crate) async fn rows(
        &mut self,
        pattern: Pattern<'_>,
    ) -> Result<Vec<Triple>, ReadError<R::Error>> {
        let mut stream = self.stream(pattern).await?;
        // bounded: every retained row is charged to the per-call triple/byte budget.
        let mut rows = Vec::new();
        while let Some(row) = stream.next(&mut self.budget).await? {
            // RDF is a set: identical repeated triples are not distinct-value ambiguity.
            if !rows.contains(&row) {
                rows.push(row);
            }
        }
        Ok(rows)
    }

    /// Pull rows only until the first match; the cursor is dropped unread after it.
    pub(crate) async fn contains(
        &mut self,
        pattern: Pattern<'_>,
    ) -> Result<bool, ReadError<R::Error>> {
        let mut stream = self.stream(pattern).await?;
        Ok(stream.next(&mut self.budget).await?.is_some())
    }

    /// Probe one exact `rdf:type` statement without retaining the entity's
    /// types. A declaration type is answered first by the caller's
    /// declaration lookup, which also covers declarations made outside the
    /// graph; the graph is queried only when the lookup does not hold it.
    /// The built-in entities are implicitly declared (Structural
    /// Specification §5.8, Table 5), and the OWL 1 types of Mapping Table 6
    /// imply their declarations.
    pub(crate) async fn has_type(
        &mut self,
        entity: &Iri<String>,
        class: Iri<String>,
    ) -> Result<bool, ReadError<R::Error>> {
        if let Some(kind) = crate::assertions::declaration_kind(&class) {
            if crate::reserved::BuiltinEntity::kind(entity) == Some(kind) {
                return Ok(true);
            }
            self.budget.query()?;
            let external = self
                .declarations
                .declared_kinds(entity)
                .await
                .map_err(ReadError::Access)?;
            self.budget.check(0)?;
            if external.contains(kind) || self.declarations.covers_graph() {
                return Ok(external.contains(kind));
            }
        }
        let implying = crate::assertions::declaration_kind(&class)
            .into_iter()
            .flat_map(crate::reserved::ImpliedDeclaration::types)
            .map(|implied: &'static Term| -> &Term { implied });
        let (subject, class) = (Subject::Iri(entity.clone()), Term::Iri(class));
        for class in std::iter::once(&class).chain(implying) {
            let typed = self
                .contains(Pattern {
                    subject: Some(&subject),
                    predicate: Some(crate::encode::iri_ref(crate::encode::RDF, "type")),
                    object: Some(class),
                })
                .await?;
            if typed {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The complete outgoing edge set of one structural node, minus the root
    /// and minus the node's own axioms (Table 16: a blank class expression
    /// may be the subject of `rdfs:subClassOf`, `owl:disjointWith`, ...),
    /// which are separate main triples. The OWL 1 DL redundant types of
    /// Mapping Table 5 are dropped.
    pub(crate) async fn outgoing(
        &mut self,
        node: &Subject,
    ) -> Result<Vec<Triple>, ReadError<R::Error>> {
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
