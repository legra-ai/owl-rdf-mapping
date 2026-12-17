//! Pass 1: parse every document once into its cached index and unite the
//! declarations of all of them.
use std::sync::Arc;

use owl_rdf_mapping::vocabulary::VocabularyTable;

use crate::corpus::Corpus;
use crate::error::RunError;
use crate::ingest::Ingest;
use crate::report::Report;

/// The united declarations of every document of `corpus`.
pub async fn collect(
    corpus: &Corpus,
    ingest: &Ingest,
    report: &mut Report,
) -> Result<Arc<VocabularyTable>, RunError> {
    let started = std::time::Instant::now();
    let mut table = VocabularyTable::new();
    let worker = ingest.clone();
    crate::pool::for_each(
        corpus,
        move |document| {
            let ingest = worker.clone();
            async move { ingest.declarations(&document).await }
        },
        |(document_table, outcome)| {
            report.vocabulary_cache(outcome);
            table.merge(document_table);
            Ok(())
        },
    )
    .await?;
    report.pass1(started.elapsed(), table.len());
    Ok(Arc::new(table))
}
