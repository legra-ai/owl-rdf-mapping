//! The interned key components of one in-memory index.
use std::borrow::Cow;

use iri_rfc3987::Iri;
use rdf_structural_model::{GraphName, Subject, Term};

use super::encoded::{EncodedValues, Renumbering};
use super::interner::{Interner, TermId};
use super::persist::{ImageReader, ImageWriter, MemoryIndexImage};
use crate::Row;
use crate::index::{
    EdgeClass, EntryOrdinal, IndexCodecError, IndexEdge, IndexEntry, PhaseRank, ServedEdge,
    ServedEntry,
};

/// One entry as interned ids. Ids are renumbered into canonical encoding
/// order before sorting, so the derived order is [`crate::index::IndexKey`]
/// order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct CompactKey {
    pub(super) graph: TermId,
    pub(super) rank: PhaseRank,
    pub(super) subject: TermId,
    pub(super) class: EdgeClass,
    /// The predicate of an outgoing edge; the descriptor of a backlink.
    pub(super) first: TermId,
    /// The object of an outgoing edge; absent for a backlink.
    pub(super) second: TermId,
}

/// Interners for every key component.
#[derive(Debug, Default)]
pub(super) struct Terms {
    graphs: Interner<GraphName>,
    subjects: Interner<Subject>,
    predicates: Interner<Iri<String>>,
    objects: Interner<Term>,
}

impl Terms {
    /// Intern one entry.
    pub(super) fn key(&mut self, entry: IndexEntry) -> Result<CompactKey, IndexCodecError> {
        let class = entry.edge().class();
        let (graph, rank, subject, edge) = entry.into_parts();
        let (first, second) = match edge {
            IndexEdge::Outgoing { predicate, object } => (
                self.predicates.intern(predicate)?,
                self.objects.intern(object)?,
            ),
            IndexEdge::AnnotatedBy(descriptor) => (self.subjects.intern(descriptor)?, TermId::NONE),
        };
        Ok(CompactKey {
            graph: self.graphs.intern(graph)?,
            rank,
            subject: self.subjects.intern(subject)?,
            class,
            first,
            second,
        })
    }

    /// Renumber every id of `keys` into canonical order, then sort and
    /// deduplicate them. Only graph and subject lookups remain afterwards.
    pub(super) fn seal(&mut self, keys: &mut Vec<CompactKey>) -> Result<(), IndexCodecError> {
        let renumberings = [
            self.graphs.seal()?,
            self.subjects.seal()?,
            self.predicates.seal()?,
            self.objects.seal()?,
        ];
        Self::renumber(keys, &renumberings);
        Ok(())
    }

    /// The image `keys` over these terms seal into, written without sealing
    /// the interners: each term is encoded once, for its order and for the
    /// image alike.
    pub(super) fn image(
        &self,
        keys: &mut Vec<CompactKey>,
    ) -> Result<MemoryIndexImage, IndexCodecError> {
        let encoded = [
            self.graphs.encode()?,
            self.subjects.encode()?,
            self.predicates.encode()?,
            self.objects.encode()?,
        ];
        Self::renumber(keys, &encoded.each_ref().map(EncodedValues::renumbering));
        let [graphs, subjects, predicates, objects] = &encoded;
        let mut image = ImageWriter::new();
        image.sorted(&self.graphs, graphs)?;
        image.sorted(&self.subjects, subjects)?;
        image.sorted(&self.predicates, predicates)?;
        image.sorted(&self.objects, objects)?;
        image.keys(keys);
        Ok(image.finish())
    }

    /// Apply the renumbering of graphs, subjects, predicates and objects to
    /// every id of `keys`, then sort and deduplicate them.
    fn renumber(keys: &mut Vec<CompactKey>, renumberings: &[Renumbering; 4]) {
        let [graphs, subjects, predicates, objects] = renumberings;
        for key in keys.iter_mut() {
            key.graph = graphs.apply(key.graph);
            key.subject = subjects.apply(key.subject);
            (key.first, key.second) = if key.class == EdgeClass::AnnotatedBy {
                (subjects.apply(key.first), key.second)
            } else {
                (predicates.apply(key.first), objects.apply(key.second))
            };
        }
        keys.sort_unstable();
        keys.dedup();
    }

    /// Append every term table to an image.
    pub(super) fn write(&self, image: &mut ImageWriter) -> Result<(), IndexCodecError> {
        image.table(&self.graphs)?;
        image.table(&self.subjects)?;
        image.table(&self.predicates)?;
        image.table(&self.objects)
    }

    /// Read every term table of an image.
    pub(super) fn read(image: &mut ImageReader<'_>) -> Result<Self, IndexCodecError> {
        Ok(Self {
            graphs: image.table()?,
            subjects: image.table()?,
            predicates: image.table()?,
            objects: image.table()?,
        })
    }

    /// Whether every id of `key` names a stored term of its table.
    pub(super) fn holds(&self, key: &CompactKey) -> bool {
        let edge = if key.class == EdgeClass::AnnotatedBy {
            self.subjects.holds(key.first) && key.second == TermId::NONE
        } else {
            self.predicates.holds(key.first) && self.objects.holds(key.second)
        };
        self.graphs.holds(key.graph) && self.subjects.holds(key.subject) && edge
    }

    /// The id of a stored graph.
    pub(super) fn graph(&self, graph: &GraphName) -> Option<TermId> {
        self.graphs.find(graph)
    }

    /// The name of a stored graph id.
    pub(super) fn graph_name(&self, id: TermId) -> &GraphName {
        self.graphs.get(id)
    }

    /// The id of a stored subject.
    pub(super) fn subject(&self, subject: &Subject) -> Option<TermId> {
        self.subjects.find(subject)
    }

    /// The id of a stored predicate.
    pub(super) fn predicate(&self, predicate: &Iri<String>) -> Option<TermId> {
        self.predicates.find(predicate)
    }

    /// The id of a stored object.
    pub(super) fn object(&self, object: &Term) -> Option<TermId> {
        self.objects.find(object)
    }

    /// Every predicate, in the order of its id.
    #[cfg(feature = "format")]
    pub(super) fn predicates(&self) -> &[Iri<String>] {
        self.predicates.values()
    }

    /// The predicate of a stored id.
    #[cfg(feature = "format")]
    pub(super) fn predicate_of(&self, id: TermId) -> &Iri<String> {
        self.predicates.get(id)
    }

    /// The subject of a stored id.
    #[cfg(feature = "format")]
    pub(super) fn subject_of(&self, id: TermId) -> &Subject {
        self.subjects.get(id)
    }

    /// The object of a stored id.
    #[cfg(feature = "format")]
    pub(super) fn object_of(&self, id: TermId) -> &Term {
        self.objects.get(id)
    }

    /// The subject that is the same node as the object `id`, if the node has
    /// statements of its own.
    #[cfg(feature = "format")]
    pub(super) fn object_as_subject(&self, id: TermId) -> Option<TermId> {
        self.subject(&match self.object_of(id) {
            Term::Iri(iri) => Subject::Iri(iri.clone()),
            Term::BlankNode(node) => Subject::BlankNode(node.clone()),
            _ => return None,
        })
    }

    /// The entry `key` stands for, lending these terms.
    pub(super) fn served(&self, key: &CompactKey, ordinal: EntryOrdinal) -> ServedEntry<'_> {
        let subject = self.subjects.get(key.subject);
        let edge = if key.class == EdgeClass::AnnotatedBy {
            ServedEdge::AnnotatedBy(ServedEntry::backlink(self.subjects.get(key.first), subject))
        } else {
            ServedEdge::Outgoing(Row::lent(
                subject,
                self.predicates.get(key.first),
                self.objects.get(key.second),
            ))
        };
        ServedEntry::new(
            Cow::Borrowed(self.graphs.get(key.graph)),
            key.rank,
            edge,
            ordinal,
        )
    }
}
