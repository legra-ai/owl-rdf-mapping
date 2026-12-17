//! Streaming RDF/XML input.
use std::num::NonZeroUsize;

use async_fs_io::AsyncFile;
use rdf_structural_model::Triple;
use rdf_xml_codec::{Config, RdfXmlReader};
use tokio::io::BufReader;

use crate::corpus::Document;
use crate::error::RunError;

/// A pull reader over one document's triples.
pub struct TripleSource {
    reader: RdfXmlReader<BufReader<AsyncFile>>,
    document: Document,
}

impl TripleSource {
    /// Open `document` for reading.
    pub async fn open(document: &Document) -> Result<Self, RunError> {
        let file = AsyncFile::open(document.path()).await?;
        let size = file.metadata().await?.len();
        let budget = NonZeroUsize::new(
            usize::try_from(size)
                .unwrap_or(usize::MAX)
                .saturating_add(1),
        )
        .expect("one more than a size is nonzero");
        let config = Config::new(document.scope(), document.base(), budget);
        Ok(Self {
            reader: RdfXmlReader::new(BufReader::with_capacity(1 << 16, file), config),
            document: document.clone(),
        })
    }

    /// The next triple, or `None` at the end of the document.
    pub async fn next(&mut self) -> Result<Option<Triple>, RunError> {
        self.reader
            .next_triple()
            .await
            .map_err(|source| RunError::Parse {
                path: self.document.path().to_owned(),
                source,
            })
    }

    /// The document's size in bytes, an estimate for sort planning.
    pub async fn size(document: &Document) -> Result<u64, RunError> {
        Ok(async_fs_io::metadata(document.path()).await?.len())
    }
}
