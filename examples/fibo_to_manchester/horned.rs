//! The competitor run: horned-owl 7.1 reads each RDF/XML document and writes
//! Manchester syntax, one document per blocking task, as many at once as
//! the mapper converts.
use std::io::{BufReader, BufWriter};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use horned_owl::io::omn;
use horned_owl::io::rdf::reader::{ConcreteRDFOntology, read};
use horned_owl::model::Ontology;
use horned_owl::model::{AnnotatedComponent, RcStr};
use horned_owl::ontology::component_mapped::RcComponentMappedOntology;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::corpus::{Corpus, Document};
use crate::error::RunError;
use crate::report::{DocumentCounts, Report};

/// Convert every document with horned-owl.
pub async fn convert(corpus: &Corpus, output: &Path, report: &mut Report) -> Result<(), RunError> {
    let permits = Arc::new(Semaphore::new(crate::pool::parallelism()));
    let mut tasks = JoinSet::new();
    for document in corpus.documents().iter() {
        let document = document.clone();
        let permit = Arc::clone(&permits)
            .acquire_owned()
            .await
            .expect("the semaphore is never closed");
        let target = document.output(output);
        if let Some(parent) = target.parent() {
            async_fs_io::ensure_dir(parent).await?;
        }
        tasks.spawn_blocking(move || {
            let result = convert_one(&document, &target);
            drop(permit);
            result
        });
        while let Some(done) = tasks.try_join_next() {
            report.document(done??, owl_rdf_mapping::cache::CacheOutcome::Miss);
        }
    }
    while let Some(done) = tasks.join_next().await {
        report.document(done??, owl_rdf_mapping::cache::CacheOutcome::Miss);
    }
    Ok(())
}

/// horned-owl is synchronous; it runs on a blocking worker, as the crate offers
/// no asynchronous reader.
fn convert_one(document: &Document, target: &Path) -> Result<DocumentCounts, RunError> {
    let failure = |message: String| RunError::Horned {
        path: document.path().to_owned(),
        message,
    };
    #[allow(clippy::disallowed_methods)]
    let input = std::fs::File::open(document.path()).map_err(|error| failure(error.to_string()))?;
    let (ontology, _incomplete): (ConcreteRDFOntology<RcStr, Rc<AnnotatedComponent<RcStr>>>, _) =
        read(&mut BufReader::new(input), Default::default())
            .map_err(|error| failure(error.to_string()))?;
    let mapped: RcComponentMappedOntology = ontology.into();
    let written = Ontology::iter(&mapped).count() as u64;
    #[allow(clippy::disallowed_methods)]
    let sink = std::fs::File::create(target).map_err(|error| failure(error.to_string()))?;
    omn::write(BufWriter::new(sink), &mapped, None).map_err(|error| failure(error.to_string()))?;
    Ok(DocumentCounts {
        written,
        ..DocumentCounts::default()
    })
}
