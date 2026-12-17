//! Reverse-map one indexed document and write it as Manchester syntax.
use std::num::NonZeroUsize;
use std::path::Path;
use std::time::{Duration, Instant};

use async_fs_io::AsyncFile;
use owl_manchester_codec::{DocumentEvent, ManchesterWriter, RenderLimits, WriteError};
use owl_rdf_mapping::index::{GraphDocumentReader, IndexedGraph, QuadIndex};
use owl_rdf_mapping::vocabulary::VocabularyTable;
use owl_rdf_mapping::{CancellationToken, CoveringDeclarations, DocumentItem, HeaderItem, Limits};
use owl_structural_model::{AnnotationSubject, Axiom, Entity, EntityKind};
use rdf_structural_model::GraphName;
use tokio::io::{AsyncWriteExt, BufWriter};

use crate::corpus::Document;
use crate::error::RunError;
use crate::report::DocumentCounts;

/// The output buffer: most Manchester documents are written in one call.
const WRITE_BUFFER: usize = 64 << 10;

fn render_limits() -> RenderLimits {
    RenderLimits {
        output_bytes: NonZeroUsize::new(1 << 20).expect("nonzero"),
        iri_bytes: NonZeroUsize::new(1 << 13).expect("nonzero"),
        depth: 32,
    }
}

impl DocumentCounts {
    fn event(item: DocumentItem) -> DocumentEvent {
        match item {
            DocumentItem::Ontology(id) => DocumentEvent::Ontology(id),
            DocumentItem::Header(HeaderItem::Import(iri)) => DocumentEvent::Import(iri),
            DocumentItem::Header(HeaderItem::Annotation(annotation)) => {
                DocumentEvent::OntologyAnnotation(Box::new(annotation))
            }
            DocumentItem::Axiom(axiom) => DocumentEvent::Axiom(axiom),
        }
    }
}

/// The declared kind a frame for `iri` is written under, most specific
/// first.
const FRAME_KINDS: [EntityKind; 6] = [
    EntityKind::Class,
    EntityKind::ObjectProperty,
    EntityKind::DataProperty,
    EntityKind::AnnotationProperty,
    EntityKind::Datatype,
    EntityKind::NamedIndividual,
];

/// Write `event`. An annotation assertion about a declared IRI whose frame is
/// not open (the index places declarations before the body) first reopens
/// the frame with that declaration again; a repeated declaration adds no
/// axiom.
async fn write_framed<W: tokio::io::AsyncWrite + Unpin + Send>(
    writer: &mut ManchesterWriter<W>,
    vocabulary: &VocabularyTable,
    event: DocumentEvent,
) -> Result<(), WriteError> {
    match writer.write_event(&event).await {
        Err(WriteError::UnframedAnnotation) => {
            let DocumentEvent::Axiom(axiom) = &event else {
                return Err(WriteError::UnframedAnnotation);
            };
            let Axiom::AnnotationAssertion {
                subject: AnnotationSubject::Iri(subject),
                ..
            } = axiom.as_ref()
            else {
                return Err(WriteError::UnframedAnnotation);
            };
            let kinds = vocabulary.kinds(subject);
            let Some(kind) = FRAME_KINDS.into_iter().find(|kind| kinds.contains(*kind)) else {
                return Err(WriteError::UnframedAnnotation);
            };
            let declaration = Axiom::declaration(Entity::new(kind, subject.clone()));
            writer
                .write_event(&DocumentEvent::Axiom(Box::new(declaration)))
                .await?;
            writer.write_event(&event).await
        }
        other => other,
    }
}

/// One rendered document: its counts and the time spent reverse-mapping
/// and writing it.
pub struct Rendered {
    pub counts: DocumentCounts,
    pub elapsed: Duration,
}

impl Rendered {
    /// Stream every entry of `index` into a Manchester document at `output`.
    pub async fn write<I: QuadIndex>(
        document: &Document,
        index: &I,
        vocabulary: &VocabularyTable,
        output: &Path,
    ) -> Result<Self, RunError> {
        let started = Instant::now();
        let counts = write_document(document, index, vocabulary, output).await?;
        Ok(Self {
            counts,
            elapsed: started.elapsed(),
        })
    }
}

/// Stream every entry of `index` into a Manchester document at `output`.
/// Refused roots and axioms Manchester syntax cannot express are counted;
/// the document continues.
async fn write_document<I: QuadIndex>(
    document: &Document,
    index: &I,
    vocabulary: &VocabularyTable,
    output: &Path,
) -> Result<DocumentCounts, RunError> {
    let path = || document.path().to_owned();
    let sink = BufWriter::with_capacity(WRITE_BUFFER, AsyncFile::create(output).await?);
    let mut writer = ManchesterWriter::new(sink, render_limits())
        .map_err(|error| RunError::Write {
            path: path(),
            message: error.to_string(),
        })?
        .with_blank_scope(document.scope());
    let graph = IndexedGraph::new(index, GraphName::Default);
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    // The united table holds every declaration of every document, this one
    // included, so typing probes never need the graph.
    let declarations = CoveringDeclarations::new(vocabulary);
    let mut reader = GraphDocumentReader::new(&graph, &declarations, &limits, &cancellation);
    let mut counts = DocumentCounts::default();
    while let Some(entry) = reader.next().await.map_err(|error| RunError::Mapping {
        path: path(),
        message: error.to_string(),
    })? {
        let (_, entry) = entry.into_parts();
        match entry.into_parts().1 {
            Err(error) => counts.refuse(&error.to_string()),
            Ok(item) => {
                match write_framed(&mut writer, vocabulary, DocumentCounts::event(item)).await {
                    Ok(()) => counts.written += 1,
                    Err(
                        error @ (WriteError::Render(_)
                        | WriteError::Unsupported { .. }
                        | WriteError::UnframedAnnotation),
                    ) => counts.unrenderable(&error.to_string()),
                    Err(error) => {
                        return Err(RunError::Write {
                            path: path(),
                            message: error.to_string(),
                        });
                    }
                }
            }
        }
    }
    writer
        .write_event(&DocumentEvent::End)
        .await
        .map_err(|error| RunError::Write {
            path: path(),
            message: error.to_string(),
        })?;
    let mut sink = writer.finish().map_err(|error| RunError::Write {
        path: path(),
        message: error.to_string(),
    })?;
    sink.flush().await.map_err(|error| RunError::Write {
        path: path(),
        message: error.to_string(),
    })?;
    Ok(counts)
}
