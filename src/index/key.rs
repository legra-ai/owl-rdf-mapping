//! Totally ordered, byte-encoded index keys.
use rdf_structural_model::{GraphName, Subject};
use serde::{Deserialize, Serialize};

use super::{EdgeClass, IndexCodecError, IndexEdge, IndexEntry, PhaseRank};

/// The canonical CBOR encoding of one subject.
///
/// Equal subjects have equal encodings, so all entries of a subject are
/// contiguous within a rank. The order between subjects is arbitrary.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SubjectKey(#[serde(with = "serde_bytes")] Vec<u8>);

impl SubjectKey {
    /// Encode a subject.
    ///
    /// # Errors
    /// Returns [`IndexCodecError::Encode`] when serialization fails.
    pub fn of(subject: &Subject) -> Result<Self, IndexCodecError> {
        Ok(Self(cbor(subject)?))
    }

    /// Decode the subject.
    ///
    /// # Errors
    /// Returns [`IndexCodecError::Decode`] for a corrupt key.
    pub fn subject(&self) -> Result<Subject, IndexCodecError> {
        decode(&self.0)
    }

    /// The encoded bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// The canonical CBOR encoding of one graph name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GraphKey(#[serde(with = "serde_bytes")] Vec<u8>);

impl GraphKey {
    /// Encode a graph name.
    ///
    /// # Errors
    /// Returns [`IndexCodecError::Encode`] when serialization fails.
    pub fn of(graph: &GraphName) -> Result<Self, IndexCodecError> {
        Ok(Self(cbor(graph)?))
    }

    /// Decode the graph name.
    ///
    /// # Errors
    /// Returns [`IndexCodecError::Decode`] for a corrupt key.
    pub fn graph(&self) -> Result<GraphName, IndexCodecError> {
        decode(&self.0)
    }
}

/// The sort key of one index entry; it carries the entry completely.
///
/// Keys sort by graph, rank, subject, edge class and edge bytes. Equal triples have
/// equal keys, so deduplicating keys applies RDF set semantics.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct IndexKey {
    graph: GraphKey,
    rank: PhaseRank,
    subject: SubjectKey,
    class: EdgeClass,
    #[serde(with = "serde_bytes")]
    edge: Vec<u8>,
}

impl IndexKey {
    /// Encode one entry.
    ///
    /// # Errors
    /// Returns [`IndexCodecError::Encode`] when serialization fails.
    pub fn of(entry: &IndexEntry) -> Result<Self, IndexCodecError> {
        Ok(Self {
            graph: GraphKey::of(entry.graph())?,
            rank: entry.rank(),
            subject: SubjectKey::of(entry.subject())?,
            class: entry.edge().class(),
            edge: cbor(entry.edge())?,
        })
    }

    /// Decode the entry.
    ///
    /// # Errors
    /// Returns [`IndexCodecError::Decode`] for a corrupt key.
    pub fn entry(&self) -> Result<IndexEntry, IndexCodecError> {
        let edge: IndexEdge = decode(&self.edge)?;
        Ok(IndexEntry::from_parts(
            self.graph.graph()?,
            self.rank,
            self.subject.subject()?,
            edge,
        ))
    }

    /// The encoded graph.
    #[must_use]
    pub fn graph(&self) -> &GraphKey {
        &self.graph
    }

    /// A fixed, decodable key for tests.
    #[cfg(test)]
    pub(crate) fn sample() -> Self {
        let iri = |local: &str| crate::encode::iri("http://example.org/", local);
        let triple = rdf_structural_model::Triple::new(
            Subject::Iri(iri("s")),
            iri("p"),
            rdf_structural_model::Term::Iri(iri("o")),
        );
        let (entry, _) =
            IndexEntry::of(rdf_structural_model::Quad::new(triple, GraphName::Default));
        Self::of(&entry).expect("a sample entry encodes")
    }

    /// The entry rank.
    #[must_use]
    pub fn rank(&self) -> PhaseRank {
        self.rank
    }

    /// The encoded subject.
    #[must_use]
    pub fn subject(&self) -> &SubjectKey {
        &self.subject
    }

    /// Whether this key belongs to the group of `subject` at `rank` of
    /// `graph`, or sorts before or after it.
    #[must_use]
    pub fn cmp_group(
        &self,
        graph: &GraphKey,
        rank: PhaseRank,
        subject: &SubjectKey,
    ) -> std::cmp::Ordering {
        (&self.graph, self.rank, &self.subject).cmp(&(graph, rank, subject))
    }

    /// Whether this key belongs to the edges of `class` in the group of
    /// `subject` at `rank` of `graph`, or sorts before or after them.
    #[must_use]
    pub fn cmp_class(
        &self,
        graph: &GraphKey,
        rank: PhaseRank,
        subject: &SubjectKey,
        class: EdgeClass,
    ) -> std::cmp::Ordering {
        (&self.graph, self.rank, &self.subject, self.class).cmp(&(graph, rank, subject, class))
    }

    /// Whether this key belongs to `graph`, or sorts before or after it.
    #[must_use]
    pub fn cmp_graph(&self, graph: &GraphKey) -> std::cmp::Ordering {
        self.graph.cmp(graph)
    }

    /// Encoded length in bytes, an estimate of retained memory.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.graph.0.len() + self.subject.0.len() + self.edge.len() + 2
    }
}

pub(in crate::index) fn cbor<T: Serialize>(value: &T) -> Result<Vec<u8>, IndexCodecError> {
    let mut bytes = Vec::new();
    ciborium::into_writer(value, &mut bytes)
        .map_err(|error| IndexCodecError::Encode(error.to_string()))?;
    Ok(bytes)
}

fn decode<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, IndexCodecError> {
    ciborium::from_reader(bytes).map_err(|error| IndexCodecError::Decode(error.to_string()))
}
