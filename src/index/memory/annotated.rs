//! Which descriptors annotate a triple, by its subject and its object.
use super::groups::SubjectGroups;
use super::interner::TermId;
use super::terms::CompactKey;
use crate::index::{EdgeClass, PhaseRank};

/// One backlink, by the source and the target that its descriptor names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct AnnotatedTarget {
    source: TermId,
    /// The object of the descriptor's `owl:annotatedTarget` edge, or
    /// [`TermId::NONE`] unless it has exactly one source, property and
    /// target. Such a descriptor is malformed, and the reverse mapping
    /// refuses every triple of the source for it, whatever its object.
    target: TermId,
    position: u32,
}

impl AnnotatedTarget {
    /// The position of the backlink in the key order.
    pub(super) fn position(self) -> usize {
        self.position as usize
    }
}

/// The backlinks of an index, sorted by source and target.
///
/// A backlink key names only the source, so without this a term with n
/// annotated axioms costs n descriptors for each of its n axioms.
#[derive(Debug)]
pub(super) struct AnnotatedTargets {
    // bounded: one small row per backlink of an index held in memory.
    rows: Vec<AnnotatedTarget>,
}

impl AnnotatedTargets {
    /// The backlinks among `keys`; `named` are the ids of the predicates
    /// `owl:annotatedSource`, `owl:annotatedProperty` and
    /// `owl:annotatedTarget`, each absent if no triple has it.
    pub(super) fn of(
        keys: &[CompactKey],
        groups: &SubjectGroups,
        named: [Option<TermId>; 3],
    ) -> Self {
        let mut rows: Vec<_> = (0_u32..)
            .zip(keys)
            .filter(|(_, key)| key.class == EdgeClass::AnnotatedBy)
            .map(|(position, key)| AnnotatedTarget {
                source: key.subject,
                target: Self::target(keys, groups, key, named).unwrap_or(TermId::NONE),
                position,
            })
            .collect();
        rows.sort_unstable();
        Self { rows }
    }

    /// The target that the descriptor of `backlink` names, if it is well
    /// formed.
    fn target(
        keys: &[CompactKey],
        groups: &SubjectGroups,
        backlink: &CompactKey,
        named: [Option<TermId>; 3],
    ) -> Option<TermId> {
        let mut objects = [None; 3];
        let own = PhaseRank::ALL
            .into_iter()
            .flat_map(|rank| &keys[groups.positions(backlink.graph, backlink.first, rank)])
            .filter(|key| key.class == EdgeClass::Outgoing);
        for key in own {
            let at = named.iter().position(|id| *id == Some(key.first));
            if let Some(object) = at.map(|at| &mut objects[at])
                && object.replace(key.second).is_some()
            {
                return None;
            }
        }
        let [Some(_), Some(_), target] = objects else {
            return None;
        };
        target
    }

    /// The backlinks of `source` whose descriptor names `target`, and those
    /// that name no single target.
    pub(super) fn of_triple(
        &self,
        source: TermId,
        target: Option<TermId>,
    ) -> [&[AnnotatedTarget]; 2] {
        let named = target.map_or(&[][..], |target| self.range(source, target));
        [named, self.range(source, TermId::NONE)]
    }

    fn range(&self, source: TermId, target: TermId) -> &[AnnotatedTarget] {
        let wanted = (source, target);
        let start = self
            .rows
            .partition_point(|row| (row.source, row.target) < wanted);
        let length = self.rows[start..].partition_point(|row| (row.source, row.target) == wanted);
        &self.rows[start..start + length]
    }
}
