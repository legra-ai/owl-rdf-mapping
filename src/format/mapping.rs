//! The body of one RDF document, as the mapper's document reader yields
//! it: ontology annotations and axioms, in the reader's order.

use std::{
    pin::Pin,
    task::{Context, Poll},
};

use futures_core::Stream;
use owl_structural_model::{DeclarationContext, DocumentItem, DocumentLocation, FormatError};
use rdf_structural_model::GraphName;

use super::{
    MappingRefusals, RefusedStatement,
    failure::Failure,
    generator::{Generator, Yield},
    header_node::HeaderNode,
    lookup::ContextLookup,
};
use crate::{
    CancellationToken, DocumentItem as MappedItem, HeaderItem, Limits, MappingError,
    index::{GraphDocumentReader, IndexedGraph, MemoryQuadIndex},
};

type Item = Result<DocumentItem, FormatError>;

/// Streams a document's body, one item per pull: ontology annotations with
/// their nested annotations, and axioms, in the order the reader yields
/// them. Nothing is reordered or held back. The reader borrows the
/// index it reads, so both live in one producer future that hands each item
/// over a one-item channel.
pub struct MappedItems {
    items: Generator<Item>,
}

/// Everything the producer owns.
struct Producer<D> {
    index: MemoryQuadIndex,
    lookup: ContextLookup<D>,
    refusals: MappingRefusals,
    location: DocumentLocation,
    limits: Limits,
}

impl MappedItems {
    pub(super) fn new<D: DeclarationContext + 'static>(
        index: MemoryQuadIndex,
        context: D,
        refusals: MappingRefusals,
        location: DocumentLocation,
        limits: Limits,
    ) -> Self {
        let producer = Producer {
            index,
            lookup: ContextLookup::new(context),
            refusals,
            location,
            limits,
        };
        Self {
            items: Generator::new(|out| producer.run(out)),
        }
    }
}

impl<D: DeclarationContext + 'static> Producer<D> {
    async fn run(self, out: Yield<Item>) {
        let graph = IndexedGraph::new(&self.index, GraphName::Default);
        let cancellation = CancellationToken::default();
        let mut reader =
            GraphDocumentReader::new(&graph, &self.lookup, &self.limits, &cancellation);
        let mut node = HeaderNode::default();
        loop {
            let entry = match reader.next().await {
                Ok(Some(entry)) => entry,
                Ok(None) => break,
                Err(error) => {
                    out.send(Err(error.into_format_error())).await;
                    return;
                }
            };
            let (root, outcome) = entry.into_parts().1.into_parts();
            let subject = root.subject();
            let item = match outcome {
                Ok(MappedItem::Ontology(_)) => {
                    node.found(subject);
                    continue;
                }
                Ok(MappedItem::Header(HeaderItem::Import(_))) => continue,
                // An annotation of another node typed owl:Ontology is not
                // this ontology's; the mapper ends a document with a
                // second header in an error once its items have streamed.
                Ok(MappedItem::Header(HeaderItem::Annotation(_))) if !node.owns(subject) => {
                    continue;
                }
                Ok(MappedItem::Header(HeaderItem::Annotation(annotation))) => {
                    Ok(DocumentItem::ontology_annotation(annotation))
                }
                Ok(MappedItem::Axiom(axiom)) => Ok(DocumentItem::Axiom(*axiom)),
                // Not a refusal: the axiom may be valid, so it is never left
                // out, whatever happens to refusals.
                Err(error) if !error.is_refusal() => Err(error.into_format_error()),
                Err(error) => match &self.refusals {
                    MappingRefusals::Skip(tally) => {
                        tally.count(&Self::kind(&error));
                        continue;
                    }
                    MappingRefusals::Observe(observer) => {
                        let statement = root.to_triple();
                        observer.refused(RefusedStatement::new(&self.location, &statement, &error));
                        continue;
                    }
                    MappingRefusals::Fail => Err(error.into_format_error()),
                },
            };
            let failed = item.is_err();
            if !out.send(item).await || failed {
                return;
            }
        }
    }

    /// The tally kind of a refusal: its variant, without the entity it
    /// names.
    fn kind(error: &MappingError) -> String {
        match error {
            MappingError::PropertyTyping { .. } => {
                "property typing required or conflicting".to_owned()
            }
            MappingError::ClassTyping(_) => "class declaration required or conflicting".to_owned(),
            MappingError::DatatypeTyping(_) => {
                "datatype declaration required or conflicting".to_owned()
            }
            MappingError::Ambiguous(_) => {
                "ambiguous RDF mapping: multiple distinct values".to_owned()
            }
            other => other.to_string(),
        }
    }
}

impl Stream for MappedItems {
    type Item = Item;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Item>> {
        Pin::new(&mut self.items).poll_next(context)
    }
}
