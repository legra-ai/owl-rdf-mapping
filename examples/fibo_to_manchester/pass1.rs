//! Pass 1: parse every document once into its cached index and unite the
//! declarations of all of them.
use std::sync::Arc;

use owl_rdf_mapping::vocabulary::VocabularyTable;

use crate::corpus::{Corpus, Fingerprinted};
use crate::error::RunError;
use crate::ingest::Ingest;
use crate::report::Report;

/// The united declarations of every document of `corpus`, and every
/// document with its cache fingerprint, in scheduling order.
pub async fn collect(
    corpus: &Corpus,
    ingest: &Ingest,
    report: &mut Report,
) -> Result<(Arc<VocabularyTable>, Vec<Fingerprinted>), RunError> {
    let started = std::time::Instant::now();
    let mut table = VocabularyTable::new();
    // bounded: one fingerprint per document of the corpus.
    let mut documents = Vec::with_capacity(corpus.len());
    let worker = ingest.clone();
    crate::pool::for_each(
        corpus.documents(),
        move |document| {
            let ingest = worker.clone();
            async move { ingest.declarations(document).await }
        },
        |(document_table, outcome, document)| {
            report.vocabulary_cache(outcome);
            table.merge(document_table);
            documents.push(document);
            Ok(())
        },
    )
    .await?;
    Fingerprinted::schedule(&mut documents);
    report.pass1(started.elapsed(), table.len());
    Ok((Arc::new(table), documents))
}
