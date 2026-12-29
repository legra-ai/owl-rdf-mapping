//! How [`RdfFormat`] takes the triples of a codec: one at a time, and none
//! that it doesn't need.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use futures_util::{FutureExt, StreamExt};
use owl_rdf_mapping::RdfFormat;
use owl_structural_model::{
    DocumentBytes, DocumentPosition, DocumentSyntax, FormatError, FormatErrorKind, FormatInput,
    NoDeclarations, OntologyFormat, OntologyId, PassedOver, TripleFormat, TripleReader,
};
use rdf_structural_model::Triple;

use super::{SHOP, held, iri, shop, typed};

/// Classes after the header.
const CLASSES: usize = 100;

/// A codec that waits before each triple, and counts how many were asked for.
#[derive(Debug, Clone, Default)]
struct Slow {
    asked: Arc<AtomicUsize>,
    /// Fails instead of giving the triple with this number.
    broken_at: Option<usize>,
}

struct SlowTriples {
    codec: Slow,
    given: usize,
}

impl Slow {
    fn asked(&self) -> usize {
        self.asked.load(Ordering::Relaxed)
    }
}

impl TripleFormat for Slow {
    type Triples<S>
        = SlowTriples
    where
        S: DocumentBytes + 'static;

    fn reads(&self, _: DocumentSyntax) -> bool {
        true
    }

    async fn triples<S: DocumentBytes + 'static>(
        &self,
        _: &mut FormatInput<'_, S>,
    ) -> Result<SlowTriples, FormatError> {
        Ok(SlowTriples {
            codec: self.clone(),
            given: 0,
        })
    }
}

impl TripleReader for SlowTriples {
    async fn next_triple(&mut self) -> Result<Option<Triple>, FormatError> {
        self.codec.asked.fetch_add(1, Ordering::Relaxed);
        tokio::task::yield_now().await;
        let number = self.given;
        self.given += 1;
        if self.codec.broken_at == Some(number) {
            return Err(FormatError::decode("broken").at(Some(DocumentPosition::START)));
        }
        Ok(match number {
            0 => Some(typed(SHOP, "Ontology")),
            1..=CLASSES => Some(typed(&format!("ex:C{number}"), "Class")),
            _ => None,
        })
    }

    fn passed_over(&self) -> PassedOver {
        PassedOver::NOTHING
    }
}

#[tokio::test]
async fn a_slow_codec_is_asked_once_for_each_triple() {
    let codec = Slow::default();
    let location = shop();
    let input = FormatInput::new(held(""), &location, DocumentSyntax::Turtle);
    let format = RdfFormat::new(codec.clone());
    let opened = format.open(input, NoDeclarations).await.unwrap();
    // The end is asked for too.
    assert_eq!(codec.asked(), 1 + CLASSES + 1);
    assert_eq!(opened.split().1.count().await, CLASSES);
}

/// Each poll takes the triple that was waited for and asks for the next one.
/// A caller that stops there leaves the rest unread.
#[tokio::test]
async fn nothing_is_read_ahead_of_the_caller() {
    let codec = Slow::default();
    let location = shop();
    let input = FormatInput::new(held(""), &location, DocumentSyntax::Turtle);
    let format = RdfFormat::new(codec.clone());
    let mut opening = Box::pin(format.open(input, NoDeclarations));
    for polls in 1..=10 {
        assert!(opening.as_mut().now_or_never().is_none());
        assert_eq!(codec.asked(), polls);
    }
    drop(opening);
    tokio::task::yield_now().await;
    assert_eq!(codec.asked(), 10);
}

#[tokio::test]
async fn the_name_leaves_the_rest_of_the_document_unread() {
    let codec = Slow::default();
    let location = shop();
    let input = FormatInput::new(held(""), &location, DocumentSyntax::Turtle);
    let name = RdfFormat::new(codec.clone()).name(input).await.unwrap();
    assert_eq!(name, Some(OntologyId::named(iri(SHOP))));
    assert_eq!(codec.asked(), 2);
}

#[tokio::test]
async fn an_error_ends_the_reading_and_keeps_its_position() {
    let codec = Slow {
        broken_at: Some(5),
        ..Slow::default()
    };
    let location = shop();
    let input = FormatInput::new(held(""), &location, DocumentSyntax::Turtle);
    let error = RdfFormat::new(codec.clone())
        .summarize(input)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::Decode);
    assert_eq!(error.position(), Some(DocumentPosition::START));
    assert_eq!(codec.asked(), 6);
}

/// A codec whose future is large.
struct Wide;

impl TripleFormat for Wide {
    type Triples<S>
        = Wide
    where
        S: DocumentBytes + 'static;

    fn reads(&self, _: DocumentSyntax) -> bool {
        true
    }

    async fn triples<S: DocumentBytes + 'static>(
        &self,
        _: &mut FormatInput<'_, S>,
    ) -> Result<Self, FormatError> {
        Ok(Self)
    }
}

impl TripleReader for Wide {
    async fn next_triple(&mut self) -> Result<Option<Triple>, FormatError> {
        let kept = [0_u8; WIDE];
        tokio::task::yield_now().await;
        std::hint::black_box(&kept);
        Ok(None)
    }

    fn passed_over(&self) -> PassedOver {
        PassedOver::NOTHING
    }
}

/// Far more than the futures of the mapping itself take.
const WIDE: usize = 64 << 10;

/// The future of a codec is not part of the caller's. The main thread of a
/// Windows process has a stack of 1 MiB, and pages of HTML once took it all.
#[tokio::test]
async fn the_future_of_the_codec_is_on_the_heap() {
    let location = shop();
    let input = || FormatInput::new(held(""), &location, DocumentSyntax::Turtle);
    let format = RdfFormat::new(Wide);
    let term = iri(SHOP);
    for bytes in [
        size_of_val(&format.open(input(), NoDeclarations)),
        size_of_val(&format.summarize(input())),
        size_of_val(&format.name(input())),
        size_of_val(&format.declared_kinds(input(), &term)),
    ] {
        assert!(bytes < WIDE, "{bytes}");
    }
}

/// Formats that are combined, as in a tuple, each pass the future of the
/// others on. Without optimisation that takes several copies on the stack.
#[tokio::test]
async fn a_whole_document_is_read_with_a_small_future() {
    let location = shop();
    let input = || FormatInput::new(held(""), &location, DocumentSyntax::Turtle);
    let format = RdfFormat::new(Wide);
    for bytes in [
        size_of_val(&format.open(input(), NoDeclarations)),
        size_of_val(&format.summarize(input())),
    ] {
        assert!(bytes < SMALL, "{bytes}");
    }
}

/// Enough for what a document is read from and for what comes out of it.
const SMALL: usize = 4 << 10;
