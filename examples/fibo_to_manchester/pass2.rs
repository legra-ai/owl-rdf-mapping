//! Pass 2: map every document's cached index to Manchester syntax.
use std::path::PathBuf;
use std::sync::Arc;

use owl_rdf_mapping::vocabulary::VocabularyTable;

use crate::corpus::Corpus;
use crate::error::RunError;
use crate::ingest::Ingest;
use crate::report::Report;

/// Convert every document; the pool bounds the documents in flight.
pub async fn convert(
    corpus: &Corpus,
    ingest: &Ingest,
    vocabulary: &Arc<VocabularyTable>,
    output: PathBuf,
    report: &mut Report,
) -> Result<(), RunError> {
    let started = std::time::Instant::now();
    let (worker, vocabulary) = (ingest.clone(), Arc::clone(vocabulary));
    crate::pool::for_each(
        corpus,
        move |document| {
            let (ingest, vocabulary) = (worker.clone(), Arc::clone(&vocabulary));
            let target = document.output(&output);
            async move {
                let (index, outcome) = ingest.index(&document, None).await?;
                let counts =
                    crate::render::write_document(&document, &index, &vocabulary, &target).await?;
                Ok((counts, outcome))
            }
        },
        |(counts, outcome)| {
            report.document(counts, outcome);
            Ok(())
        },
    )
    .await?;
    report.pass2(started.elapsed());
    Ok(())
}
