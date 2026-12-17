//! Consumed triples and the final passes over the ones left over
//! (Mapping §3: an OWL 2 DL graph leaves no triple unconsumed).
use rdf_structural_model::Subject;

use super::DocumentReader;
use crate::decode::StandaloneStructure;
use crate::{DeclarationLookup, RdfRead, ReadError, Row, TripleCursor};

/// The state of the final passes over unconsumed triples.
pub(super) enum Leftovers<C> {
    /// The scan has not ended.
    Pending,
    /// First pass: translating each unconsumed blank node that no axiom
    /// used as a standalone structure, which consumes its triples.
    Translating { cursor: C, last: Option<Subject> },
    /// Second pass: reporting what is still unconsumed.
    Reporting(C),
    /// Done, or the backend keeps no marks.
    Done,
}

impl<'a, R: RdfRead + 'a, D: DeclarationLookup<R::Error>> DocumentReader<'a, R, D> {
    /// End the item begun with [`RdfRead::begin_consumption`]: when
    /// `consumed`, mark the scanned row and every row its decode read.
    pub(super) async fn consume(&mut self, consumed: bool) -> Result<(), ReadError<R::Error>> {
        if consumed {
            self.graph
                .consume_scanned()
                .await
                .map_err(ReadError::Access)?;
        }
        self.graph
            .end_consumption(consumed)
            .await
            .map_err(ReadError::Access)
    }

    /// The next triple no item and no standalone structure consumed.
    pub(super) async fn leftover(&mut self) -> Result<Option<Row<'a>>, ReadError<R::Error>> {
        loop {
            self.check()?;
            match &mut self.leftovers {
                Leftovers::Pending => {
                    self.leftovers = match self.unconsumed().await? {
                        Some(cursor) => Leftovers::Translating { cursor, last: None },
                        None => Leftovers::Done,
                    };
                }
                Leftovers::Translating { cursor, last } => {
                    let Some(triple) = cursor.next().await.map_err(ReadError::Access)? else {
                        self.leftovers = match self.unconsumed().await? {
                            Some(cursor) => Leftovers::Reporting(cursor),
                            None => Leftovers::Done,
                        };
                        continue;
                    };
                    let subject = triple.subject();
                    if matches!(subject, Subject::BlankNode(_)) && last.as_ref() != Some(subject) {
                        *last = Some(subject.clone());
                        self.translate(&triple).await?;
                    }
                }
                Leftovers::Reporting(cursor) => {
                    let next = cursor.next().await.map_err(ReadError::Access)?;
                    if next.is_none() {
                        self.leftovers = Leftovers::Done;
                    }
                    return Ok(next);
                }
                Leftovers::Done => return Ok(None),
            }
        }
    }

    async fn unconsumed(&mut self) -> Result<Option<R::Cursor<'a>>, ReadError<R::Error>> {
        let graph: &'a R = self.graph;
        graph
            .unconsumed(self.limits.max_term_bytes)
            .await
            .map_err(ReadError::Access)
    }

    /// Translate the subject of `triple` as each standalone structure in
    /// turn; the first that succeeds consumes the triples it read.
    async fn translate(&mut self, triple: &Row<'_>) -> Result<(), ReadError<R::Error>> {
        // A structure has no main triple: the decoder excludes its main
        // triple from a node's edges, so it gets one no graph holds.
        let main = Row::shared(StandaloneStructure::main(triple.subject()));
        for structure in StandaloneStructure::ALL {
            self.graph.begin_consumption();
            let translated = self
                .decoder(&main)?
                .standalone(triple.subject(), structure)
                .await;
            // The rescue scan serves no scanned row: only the decode's rows.
            self.graph
                .end_consumption(matches!(translated, Ok(true)))
                .await
                .map_err(ReadError::Access)?;
            match translated {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(ReadError::Mapping(_)) => {}
                Err(access) => return Err(access),
            }
        }
        Ok(())
    }
}
