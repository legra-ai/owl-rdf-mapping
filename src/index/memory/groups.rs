//! Where each subject's keys lie in a sealed index.
use std::ops::Range;

use hashbrown::HashMap;

use super::interner::TermId;
use super::terms::CompactKey;
use crate::index::{IndexCodecError, PhaseRank};

/// The key range of every (graph, rank, subject) group of a sorted key
/// list, found by one lookup instead of a binary search per rank.
#[derive(Debug)]
pub(super) enum SubjectGroups {
    /// The keys of one graph: per rank, the first position of every subject
    /// id, so a group runs to the first position of the next id.
    Dense {
        graph: TermId,
        subjects: usize,
        // bounded: three positions per subject id of an index held in memory.
        starts: Vec<u32>,
    },
    /// The keys of several graphs, by (graph, subject).
    Sparse {
        // bounded: one entry per (graph, subject) of an index held in memory.
        spans: HashMap<(TermId, TermId), [Range<u32>; 3]>,
    },
}

/// One run of keys sharing graph, rank and subject.
struct Group {
    graph: TermId,
    rank: PhaseRank,
    subject: TermId,
    span: Range<u32>,
}

impl SubjectGroups {
    /// The groups of `keys`, which are sorted by graph, rank and subject.
    ///
    /// # Errors
    /// Returns [`IndexCodecError::Encode`] for more than `u32::MAX` keys.
    pub(super) fn of(keys: &[CompactKey]) -> Result<Self, IndexCodecError> {
        let total = u32::try_from(keys.len()).map_err(|_| {
            IndexCodecError::Encode("an in-memory index holds at most u32::MAX keys".into())
        })?;
        let graph = keys.first().map_or(TermId::NONE, |key| key.graph);
        if keys.last().is_some_and(|key| key.graph != graph) {
            return Ok(Self::sparse(keys));
        }
        let subjects = keys
            .iter()
            .map(|key| key.subject.to_bits() as usize + 1)
            .max()
            .unwrap_or(0);
        let stride = subjects + 1;
        let mut starts = vec![u32::MAX; 3 * stride + 1];
        for group in Self::groups(keys) {
            starts[Self::slot(group.rank) * stride + group.subject.to_bits() as usize] =
                group.span.start;
        }
        let mut next = total;
        for start in starts.iter_mut().rev() {
            if *start == u32::MAX {
                *start = next;
            }
            next = *start;
        }
        Ok(Self::Dense {
            graph,
            subjects,
            starts,
        })
    }

    fn sparse(keys: &[CompactKey]) -> Self {
        let mut spans: HashMap<(TermId, TermId), [Range<u32>; 3]> = HashMap::new();
        for group in Self::groups(keys) {
            spans.entry((group.graph, group.subject)).or_default()[Self::slot(group.rank)] =
                group.span;
        }
        Self::Sparse { spans }
    }

    /// Every group of `keys`, whose length fits in `u32`.
    fn groups(keys: &[CompactKey]) -> impl Iterator<Item = Group> + '_ {
        let mut start = 0;
        std::iter::from_fn(move || {
            let first = keys.get(start)?;
            let same = |key: &&CompactKey| {
                (key.graph, key.rank, key.subject) == (first.graph, first.rank, first.subject)
            };
            let end = start + keys[start..].iter().take_while(same).count();
            // In range: the caller checked that the key count fits in u32.
            let span = start as u32..end as u32;
            start = end;
            Some(Group {
                graph: first.graph,
                rank: first.rank,
                subject: first.subject,
                span,
            })
        })
    }

    /// The positions of the keys of `subject` in `graph` at `rank`.
    pub(super) fn positions(
        &self,
        graph: TermId,
        subject: TermId,
        rank: PhaseRank,
    ) -> Range<usize> {
        match self {
            Self::Dense {
                graph: held,
                subjects,
                starts,
            } => {
                let id = subject.to_bits() as usize;
                if graph != *held || id >= *subjects {
                    return 0..0;
                }
                let at = Self::slot(rank) * (subjects + 1) + id;
                starts[at] as usize..starts[at + 1] as usize
            }
            Self::Sparse { spans } => spans.get(&(graph, subject)).map_or(0..0, |spans| {
                let span = &spans[Self::slot(rank)];
                span.start as usize..span.end as usize
            }),
        }
    }

    fn slot(rank: PhaseRank) -> usize {
        match rank {
            PhaseRank::Header => 0,
            PhaseRank::Typing => 1,
            PhaseRank::Body => 2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SubjectGroups, TermId};
    use crate::index::memory::terms::CompactKey;
    use crate::index::{EdgeClass, PhaseRank};

    fn key(graph: u32, rank: PhaseRank, subject: u32, first: u32) -> CompactKey {
        CompactKey {
            graph: TermId::from_bits(graph),
            rank,
            subject: TermId::from_bits(subject),
            class: EdgeClass::Outgoing,
            first: TermId::from_bits(first),
            second: TermId::NONE,
        }
    }

    /// Every lookup agrees with a filter over the keys.
    fn assert_agrees(keys: &[CompactKey]) {
        let groups = SubjectGroups::of(keys).expect("few keys");
        for graph in 0..3 {
            for subject in 0..5 {
                for rank in PhaseRank::ALL {
                    let (graph, subject) = (TermId::from_bits(graph), TermId::from_bits(subject));
                    let expected: Vec<usize> = (0..keys.len())
                        .filter(|at| {
                            let key = &keys[*at];
                            (key.graph, key.rank, key.subject) == (graph, rank, subject)
                        })
                        .collect();
                    let found: Vec<usize> = groups.positions(graph, subject, rank).collect();
                    assert_eq!(found, expected, "{graph:?} {rank:?} {subject:?}");
                }
            }
        }
    }

    #[test]
    fn one_graph_and_several_graphs_find_the_same_groups_a_filter_does() {
        let one = [
            key(0, PhaseRank::Header, 1, 0),
            key(0, PhaseRank::Typing, 0, 0),
            key(0, PhaseRank::Typing, 0, 1),
            key(0, PhaseRank::Typing, 3, 0),
            key(0, PhaseRank::Body, 0, 0),
            key(0, PhaseRank::Body, 3, 0),
            key(0, PhaseRank::Body, 3, 1),
        ];
        assert!(matches!(
            SubjectGroups::of(&one),
            Ok(SubjectGroups::Dense { .. })
        ));
        assert_agrees(&one);
        let several = [
            key(0, PhaseRank::Typing, 2, 0),
            key(0, PhaseRank::Body, 2, 0),
            key(1, PhaseRank::Header, 2, 0),
            key(1, PhaseRank::Body, 4, 0),
            key(1, PhaseRank::Body, 4, 1),
        ];
        assert!(matches!(
            SubjectGroups::of(&several),
            Ok(SubjectGroups::Sparse { .. })
        ));
        assert_agrees(&several);
        assert_agrees(&[]);
    }
}
