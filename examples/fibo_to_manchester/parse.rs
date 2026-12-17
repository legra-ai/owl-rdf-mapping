//! Streaming RDF/XML input.
use std::io::Cursor;
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::task::{Context, Poll};

use async_fs_io::AsyncFile;
use rdf_structural_model::Triple;
use rdf_xml_codec::{Config, RdfXmlReader};
use tokio::io::{AsyncRead, ReadBuf};

use crate::corpus::Document;
use crate::error::RunError;

/// The largest document read whole, in one blocking job, before parsing; a
/// larger one is streamed from the file.
const WHOLE_READ_BYTES: u64 = 1 << 20;

/// A document's bytes: read whole when small, else streamed.
enum DocumentInput {
    Whole(Cursor<Vec<u8>>),
    Streamed(AsyncFile),
}

impl DocumentInput {
    /// Open `document` of `size` bytes; a small one is opened, read and
    /// closed in one blocking job.
    async fn open(document: &Document, size: u64) -> Result<Self, RunError> {
        if size > WHOLE_READ_BYTES {
            return Ok(Self::Streamed(AsyncFile::open(document.path()).await?));
        }
        let limit = usize::try_from(WHOLE_READ_BYTES).unwrap_or(usize::MAX);
        let path = document.path().to_owned();
        let bytes = async_fs_io::with_blocking_fs(move |fs| fs.read_bounded(&path, limit)).await?;
        Ok(Self::Whole(Cursor::new(bytes)))
    }
}

impl AsyncRead for DocumentInput {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Whole(bytes) => Pin::new(bytes).poll_read(context, buffer),
            Self::Streamed(file) => Pin::new(file).poll_read(context, buffer),
        }
    }
}

/// A pull reader over one document's triples.
pub struct TripleSource {
    reader: RdfXmlReader<DocumentInput>,
    document: Document,
}

impl TripleSource {
    /// Open `document` for reading.
    pub async fn open(document: &Document) -> Result<Self, RunError> {
        let size = document.size();
        let input = DocumentInput::open(document, size).await?;
        let budget = NonZeroUsize::new(
            usize::try_from(size)
                .unwrap_or(usize::MAX)
                .saturating_add(1),
        )
        .expect("one more than a size is nonzero");
        let config = Config::new(document.scope(), document.base(), budget);
        Ok(Self {
            reader: RdfXmlReader::new(input, config),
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
}
