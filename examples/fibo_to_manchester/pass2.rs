//! Pass 2: index and map every document to Manchester syntax.
use std::path::PathBuf;
use std::sync::Arc;

use owl_rdf_mapping::vocabulary::VocabularyTable;

use crate::corpus::Fingerprinted;
use crate::error::RunError;
use crate::ingest::{DocumentIndex, Ingest};
use crate::render::Rendered;
use crate::report::{IndexSource, Report};

/// Convert every document; the pool bounds the documents in flight.
pub async fn convert(
    documents: &[Fingerprinted],
    ingest: &Ingest,
    vocabulary: &Arc<VocabularyTable>,
    output: PathBuf,
    report: &mut Report,
) -> Result<(), RunError> {
    let started = std::time::Instant::now();
    let (worker, vocabulary) = (ingest.clone(), Arc::clone(vocabulary));
    crate::pool::for_each(
        documents,
        move |fingerprinted: Fingerprinted| {
            let (ingest, vocabulary) = (worker.clone(), Arc::clone(&vocabulary));
            let target = fingerprinted.document().output(&output);
            async move {
                let indexed = ingest.index(&fingerprinted).await?;
                let document = fingerprinted.document();
                let (rendered, source) = match &indexed.index {
                    DocumentIndex::Memory(index, outcome) => (
                        Rendered::write(document, index, &vocabulary, &target).await?,
                        IndexSource::Memory(*outcome),
                    ),
                    DocumentIndex::Sealed(index, outcome) => (
                        Rendered::write(document, index, &vocabulary, &target).await?,
                        IndexSource::Run(*outcome),
                    ),
                };
                Ok((rendered, source, indexed.elapsed))
            }
        },
        |(rendered, source, indexing)| {
            report.document(rendered, source, indexing);
            Ok(())
        },
    )
    .await?;
    report.pass2(started.elapsed());
    Ok(())
}
