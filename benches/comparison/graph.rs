//! An in-memory graph for the asynchronous reverse mapping, indexed by
//! subject and by object like the indexes horned-owl builds while parsing.
//! The indexes key on term hashes, so they copy no term; the cursor's
//! pattern check discards hash collisions.

use std::{
    collections::HashMap,
    convert::Infallible,
    hash::{BuildHasher, Hash, RandomState},
};

use owl_rdf_mapping::{Pattern, RdfRead, TripleCursor};
use rdf_structural_model::{Subject, Term, Triple};

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const OWL_ONTOLOGY: &str = "http://www.w3.org/2002/07/owl#Ontology";

/// Parsed triples with subject and object indexes into them.
pub struct Graph {
    rows: Vec<Triple>,
    hasher: RandomState,
    by_subject: HashMap<u64, Vec<u32>>,
    by_object: HashMap<u64, Vec<u32>>,
}

impl Graph {
    pub fn index(rows: Vec<Triple>) -> Self {
        let hasher = RandomState::new();
        let mut by_subject: HashMap<u64, Vec<u32>> = HashMap::new();
        let mut by_object: HashMap<u64, Vec<u32>> = HashMap::new();
        for (position, row) in rows.iter().enumerate() {
            let position = u32::try_from(position).expect("fewer than 2^32 triples");
            let subject = hasher.hash_one(row.subject());
            by_subject.entry(subject).or_default().push(position);
            let object = hasher.hash_one(row.object());
            by_object.entry(object).or_default().push(position);
        }
        Self {
            rows,
            hasher,
            by_subject,
            by_object,
        }
    }

    /// The main triple of every axiom: each statement about a named subject,
    /// apart from the ontology header.
    pub fn roots(&self) -> impl Iterator<Item = &Triple> {
        self.rows.iter().filter(|row| {
            matches!(row.subject(), Subject::Iri(_))
                && !(row.predicate().as_str() == RDF_TYPE
                    && matches!(row.object(), Term::Iri(class) if class.as_str() == OWL_ONTOLOGY))
        })
    }

    fn hash(&self, term: &impl Hash) -> u64 {
        self.hasher.hash_one(term)
    }

    fn candidates(&self, pattern: &Pattern) -> &[u32] {
        let found = match (&pattern.subject, &pattern.object) {
            (Some(subject), _) => self.by_subject.get(&self.hash(subject)),
            (None, Some(object)) => self.by_object.get(&self.hash(object)),
            (None, None) => unreachable!("the mapper always binds a subject or an object"),
        };
        found.map_or(&[], Vec::as_slice)
    }
}

/// The matching rows among one index entry.
pub struct Cursor<'a> {
    graph: &'a Graph,
    pattern: Pattern,
    positions: std::slice::Iter<'a, u32>,
}

impl TripleCursor for Cursor<'_> {
    type Error = Infallible;

    async fn next(&mut self) -> Result<Option<Triple>, Self::Error> {
        for &position in self.positions.by_ref() {
            let row = &self.graph.rows[position as usize];
            if self.pattern.matches(row) {
                return Ok(Some(row.clone()));
            }
        }
        Ok(None)
    }
}

impl RdfRead for Graph {
    type Error = Infallible;
    type Cursor<'a> = Cursor<'a>;

    async fn query(&self, pattern: Pattern, _: usize) -> Result<Self::Cursor<'_>, Self::Error> {
        let positions = self.candidates(&pattern).iter();
        Ok(Cursor {
            graph: self,
            pattern,
            positions,
        })
    }
}
