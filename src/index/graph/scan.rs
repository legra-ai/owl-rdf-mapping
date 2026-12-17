//! The full scan of one graph with its ontology headers first.
use futures_util::StreamExt;
use rdf_structural_model::{GraphName, Subject};

use super::IndexedReadError;
use crate::index::{PhaseRank, QuadIndex, ServedEntry};

/// At most this many ontology subjects are held while scanning a graph; a
/// document has one ontology header and the reverse mapping refuses a second.
const MAX_ONTOLOGIES: usize = 64;

enum Phase<'a, I: QuadIndex + 'a> {
    /// Not started.
    Start,
    /// Emitting the group of `ontologies[at]`, then the rest from `rest`.
    Groups {
        at: usize,
        group: Option<I::Entries<'a>>,
        rest: I::Entries<'a>,
        peeked: Option<ServedEntry<'a>>,
    },
    /// Emitting every remaining entry not of an ontology subject.
    Rest {
        rest: I::Entries<'a>,
        peeked: Option<ServedEntry<'a>>,
    },
    Done,
}

/// Streams the ontology subjects' complete groups, then every other entry in
/// index order, so headers precede axioms whatever the subject order.
pub(super) struct HeaderFirstScan<'a, I: QuadIndex + 'a> {
    index: &'a I,
    graph: GraphName,
    // bounded: at most MAX_ONTOLOGIES subjects.
    ontologies: Vec<Subject>,
    phase: Phase<'a, I>,
}

impl<'a, I: QuadIndex + 'a> HeaderFirstScan<'a, I> {
    pub(super) fn new(index: &'a I, graph: GraphName) -> Self {
        Self {
            index,
            graph,
            ontologies: Vec::new(),
            phase: Phase::Start,
        }
    }

    pub(super) async fn next(
        &mut self,
    ) -> Result<Option<ServedEntry<'a>>, IndexedReadError<I::Error>> {
        loop {
            match &mut self.phase {
                Phase::Start => self.start().await?,
                Phase::Groups { at, group, .. } => {
                    if let Some(stream) = group {
                        if let Some(entry) = stream.next().await {
                            return entry.map(Some).map_err(IndexedReadError::Index);
                        }
                        *group = None;
                        *at += 1;
                    }
                    if let Some(subject) = self.ontologies.get(*at) {
                        let stream = self
                            .index
                            .group(&self.graph, subject)
                            .await
                            .map_err(IndexedReadError::Index)?;
                        *group = Some(stream);
                        continue;
                    }
                    {
                        let Phase::Groups { rest, peeked, .. } =
                            std::mem::replace(&mut self.phase, Phase::Done)
                        else {
                            unreachable!("matched above")
                        };
                        self.phase = Phase::Rest { rest, peeked };
                    }
                }
                Phase::Rest { rest, peeked } => {
                    let entry = match peeked.take() {
                        Some(entry) => entry,
                        None => match rest.next().await {
                            Some(entry) => entry.map_err(IndexedReadError::Index)?,
                            None => {
                                self.phase = Phase::Done;
                                continue;
                            }
                        },
                    };
                    if entry.rank() != PhaseRank::Header
                        && !self
                            .ontologies
                            .iter()
                            .any(|ontology| entry.is_about(ontology))
                    {
                        return Ok(Some(entry));
                    }
                }
                Phase::Done => return Ok(None),
            }
        }
    }

    /// Collect the ontology subjects from the leading header rank.
    async fn start(&mut self) -> Result<(), IndexedReadError<I::Error>> {
        let mut rest = self
            .index
            .roots(&self.graph)
            .await
            .map_err(IndexedReadError::Index)?;
        let mut peeked = None;
        while let Some(entry) = rest.next().await {
            let entry = entry.map_err(IndexedReadError::Index)?;
            if entry.rank() != PhaseRank::Header {
                peeked = Some(entry);
                break;
            }
            if !self
                .ontologies
                .iter()
                .any(|ontology| entry.is_about(ontology))
            {
                if self.ontologies.len() == MAX_ONTOLOGIES {
                    return Err(IndexedReadError::TooManyOntologies {
                        limit: MAX_ONTOLOGIES,
                    });
                }
                self.ontologies.push(entry.group_subject().into_owned());
            }
        }
        self.phase = Phase::Groups {
            at: 0,
            group: None,
            rest,
            peeked,
        };
        Ok(())
    }
}
