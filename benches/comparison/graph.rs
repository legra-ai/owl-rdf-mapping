//! An in-memory graph for the asynchronous reverse mapping, indexed by
//! subject and by object like the indexes horned-owl builds while parsing.
//!
//! Terms are interned as horned-owl interns its strings: each distinct term
//! is held once and a row is three term numbers. The indexes are row
//! positions sorted by subject and by object number.

use std::{
    convert::Infallible,
    hash::{BuildHasher, RandomState},
};

use hashbrown::HashTable;
use owl_rdf_mapping::{OwnedPattern, Pattern, RdfRead, Row, TripleCursor};
use rdf_structural_model::{Subject, Term, Triple};

/// Interned triples with subject and object indexes into them.
pub struct Graph {
    /// Every distinct term once, numbered by position.
    terms: Vec<Term>,
    /// Term numbers by term hash: the interner, which copies no term.
    numbers: HashTable<u32>,
    hasher: RandomState,
    rows: Vec<[u32; 3]>,
    /// Row positions ordered by subject number, then by object number.
    by_subject: Vec<u32>,
    by_object: Vec<u32>,
}

fn subject_term(subject: &Subject) -> Term {
    match subject {
        Subject::Iri(iri) => Term::Iri(iri.clone()),
        Subject::BlankNode(node) => Term::BlankNode(node.clone()),
        Subject::Extension(never) => match *never {},
    }
}

impl Graph {
    /// Index the triples of `rows` as they stream in.
    pub fn index(rows: impl IntoIterator<Item = Triple>) -> Self {
        let mut graph = Self {
            terms: Vec::new(),
            numbers: HashTable::new(),
            hasher: RandomState::new(),
            rows: Vec::new(),
            by_subject: Vec::new(),
            by_object: Vec::new(),
        };
        let rows = rows.into_iter();
        graph.rows.reserve_exact(rows.size_hint().0);
        for triple in rows {
            let (subject, predicate, object) = triple.into_parts();
            let row = [
                graph.intern(subject_term(&subject)),
                graph.intern(Term::Iri(predicate)),
                graph.intern(object),
            ];
            graph.rows.push(row);
        }
        graph.rows.shrink_to_fit();
        graph.terms.shrink_to_fit();
        let positions = 0..u32::try_from(graph.rows.len()).expect("fewer than 2^32 triples");
        let mut by_subject: Vec<u32> = positions.clone().collect();
        by_subject.sort_unstable_by_key(|&position| graph.rows[position as usize][0]);
        let mut by_object: Vec<u32> = positions.collect();
        by_object.sort_unstable_by_key(|&position| graph.rows[position as usize][2]);
        graph.by_subject = by_subject;
        graph.by_object = by_object;
        graph
    }

    fn intern(&mut self, term: Term) -> u32 {
        let hash = self.hasher.hash_one(&term);
        let terms = &self.terms;
        if let Some(&number) = self
            .numbers
            .find(hash, |&number| terms[number as usize] == term)
        {
            return number;
        }
        let number = u32::try_from(self.terms.len()).expect("fewer than 2^32 terms");
        self.terms.push(term);
        let (terms, hasher) = (&self.terms, &self.hasher);
        self.numbers.insert_unique(hash, number, |&number| {
            hasher.hash_one(&terms[number as usize])
        });
        number
    }

    /// The number of `term`, if the graph holds it.
    fn number(&self, term: &Term) -> Option<u32> {
        self.numbers
            .find(self.hasher.hash_one(term), |&number| {
                self.terms[number as usize] == *term
            })
            .copied()
    }

    fn term(&self, number: u32) -> &Term {
        &self.terms[number as usize]
    }

    /// Whether row `position` matches `pattern`, comparing interned terms.
    fn matches(&self, position: usize, pattern: &OwnedPattern) -> bool {
        let [subject, predicate, object] = self.rows[position];
        pattern
            .subject
            .as_ref()
            .is_none_or(|wanted| match (wanted, self.term(subject)) {
                (Subject::Iri(a), Term::Iri(b)) => a == b,
                (Subject::BlankNode(a), Term::BlankNode(b)) => a == b,
                _ => false,
            })
            && pattern
                .predicate
                .as_ref()
                .is_none_or(|wanted| matches!(self.term(predicate), Term::Iri(b) if wanted == b))
            && pattern
                .object
                .as_ref()
                .is_none_or(|wanted| wanted == self.term(object))
    }

    /// The triple of row `position`.
    fn triple(&self, position: usize) -> Triple {
        let [subject, predicate, object] = self.rows[position];
        let subject = Subject::try_from(self.term(subject).clone()).expect("interned subject");
        let Term::Iri(predicate) = self.term(predicate).clone() else {
            unreachable!("interned predicate is an IRI")
        };
        Triple::new(subject, predicate, self.term(object).clone())
    }

    /// The rows a pattern can match: one index range when it binds the
    /// subject or object, else every row (the document reader's scan).
    fn candidates(&self, pattern: &OwnedPattern) -> Candidates<'_> {
        let (index, column, term) = match (&pattern.subject, &pattern.object) {
            (Some(subject), _) => (&self.by_subject, 0, subject_term(subject)),
            (None, Some(object)) => (&self.by_object, 2, object.clone()),
            (None, None) => return Candidates::Scan(0..self.rows.len()),
        };
        let Some(number) = self.number(&term) else {
            return Candidates::Entry([].iter());
        };
        let key = |&position: &u32| self.rows[position as usize][column];
        let start = index.partition_point(|position| key(position) < number);
        let end = start + index[start..].partition_point(|position| key(position) == number);
        Candidates::Entry(index[start..end].iter())
    }
}

/// Row positions to test against a pattern.
enum Candidates<'a> {
    Entry(std::slice::Iter<'a, u32>),
    Scan(std::ops::Range<usize>),
}

impl Iterator for Candidates<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        match self {
            Self::Entry(positions) => positions.next().map(|&position| position as usize),
            Self::Scan(positions) => positions.next(),
        }
    }
}

/// The matching rows among the candidates.
pub struct Cursor<'a> {
    graph: &'a Graph,
    pattern: OwnedPattern,
    positions: Candidates<'a>,
}

impl<'a> TripleCursor<'a> for Cursor<'a> {
    type Error = Infallible;

    async fn next(&mut self) -> Result<Option<Row<'a>>, Self::Error> {
        for position in self.positions.by_ref() {
            if self.graph.matches(position, &self.pattern) {
                return Ok(Some(Row::shared(self.graph.triple(position))));
            }
        }
        Ok(None)
    }
}

impl RdfRead for Graph {
    type Error = Infallible;
    type Cursor<'a> = Cursor<'a>;

    async fn query(&self, pattern: Pattern<'_>, _: usize) -> Result<Self::Cursor<'_>, Self::Error> {
        let pattern = pattern.owned();
        let positions = self.candidates(&pattern);
        Ok(Cursor {
            graph: self,
            pattern,
            positions,
        })
    }
}
