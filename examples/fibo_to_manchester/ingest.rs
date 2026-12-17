//! Parse each document into its index and its declaration table.
//!
//! A document that fits [`IN_MEMORY_DOCUMENT_BYTES`] is parsed into an
//! interned in-memory index whose checked image is cached; a larger one is
//! indexed by the sort governor into a cached run file. Later runs reuse
//! both without parsing.
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use owl_rdf_mapping::cache::{
    CacheBudget, CacheOutcome, DocumentEntry, IndexCache, InputFingerprint,
};
use owl_rdf_mapping::index::{
    GovernedQuadIndexWriter, GraphScope, MemoryQuadIndex, MemoryQuadIndexWriter, QuadIndexWriter,
    ResidencyLimit, SealedQuadIndex,
};
use owl_rdf_mapping::vocabulary::VocabularyTable;
use rdf_structural_model::{GraphName, Quad};
use sort_governor::{MemoryPressure, SortSpec, SorterConfig, SorterHandle, StaticPressure};

use crate::corpus::{Document, Fingerprinted};
use crate::error::RunError;
use crate::parse::TripleSource;

/// Memory the sort governor may plan with.
const SORT_MEMORY_BYTES: u64 = 1 << 30;

/// The largest document, in bytes of RDF/XML, indexed in memory.
const IN_MEMORY_DOCUMENT_BYTES: u64 = 64 << 20;

/// A document's index and where it came from.
pub enum DocumentIndex {
    /// In memory, loaded from its cached image or built on a miss.
    Memory(MemoryQuadIndex, CacheOutcome),
    /// A governed run file, built on a cache miss.
    Sealed(SealedQuadIndex, CacheOutcome),
}

/// One document's index with the time spent parsing and indexing it.
pub struct Indexed {
    pub index: DocumentIndex,
    pub elapsed: Duration,
}

/// The cache and the sort governor every large document is indexed through.
#[derive(Clone)]
pub struct Ingest {
    cache: IndexCache,
    sorter: SorterHandle,
}

impl Ingest {
    /// Open the cache at `directory`, with sort scratch space inside it.
    pub async fn open(directory: &Path) -> Result<Self, RunError> {
        let cache = IndexCache::open(directory.to_owned(), CacheBudget::default()).await?;
        let pressure: Arc<dyn MemoryPressure> = Arc::new(StaticPressure::new(SORT_MEMORY_BYTES, 0));
        let scratch = directory.join("scratch");
        let sorter = SorterHandle::spawn(SorterConfig::from_fd_limit(256), 160, pressure, scratch);
        Ok(Self { cache, sorter })
    }

    /// The document's declaration table, collected by one parse on a miss,
    /// and the document with its cache fingerprint. That parse also builds
    /// the in-memory index of a document that fits and publishes its image
    /// in the same cache entry, so pass 2 does not parse it again.
    pub async fn declarations(
        &self,
        document: Document,
    ) -> Result<(VocabularyTable, CacheOutcome, Fingerprinted), RunError> {
        let failed = |error: &dyn std::fmt::Display| RunError::Vocabulary {
            path: document.path().to_owned(),
            message: error.to_string(),
        };
        let input = InputFingerprint::of(document.path())
            .await
            .map_err(|error| failed(&error))?;
        let (table, outcome) = if document.size() > IN_MEMORY_DOCUMENT_BYTES {
            self.cache
                .vocabulary(&input, || Self::observe(&document))
                .await
                .map_err(|error| failed(&error))?
        } else {
            self.cache
                .document_declarations(&input, || Self::collect(&document))
                .await
                .map_err(|error| failed(&error))?
        };
        Ok((table, outcome, document.fingerprinted(input)))
    }

    /// The declarations of a document too large to index in memory.
    async fn observe(document: &Document) -> Result<VocabularyTable, RunError> {
        let mut table = VocabularyTable::new();
        let mut source = TripleSource::open(document).await?;
        while let Some(triple) = source.next().await? {
            table.observe(&triple);
        }
        Ok(table)
    }

    /// The declarations of a document and its index image. Pass 2 loads the
    /// index from its image, so only the image is built.
    async fn collect(document: &Document) -> Result<DocumentEntry, RunError> {
        let (table, writer) = Self::parse(document).await?;
        let image = writer
            .into_image()
            .map_err(|source| document.memory_index_failed(source))?;
        Ok(DocumentEntry::new(table, image))
    }

    /// Parse `document` into its declarations and an unsealed index.
    async fn parse(
        document: &Document,
    ) -> Result<(VocabularyTable, MemoryQuadIndexWriter), RunError> {
        let mut table = VocabularyTable::new();
        let mut writer = MemoryQuadIndexWriter::new(GraphScope::Union);
        let mut source = TripleSource::open(document).await?;
        while let Some(triple) = source.next().await? {
            table.observe(&triple);
            writer
                .push(Quad::new(triple, GraphName::Default))
                .map_err(|source| document.memory_index_failed(source))?;
        }
        Ok((table, writer))
    }

    /// The document's index: in memory when it fits, otherwise its cached
    /// governed run.
    pub async fn index(&self, fingerprinted: &Fingerprinted) -> Result<Indexed, RunError> {
        let started = Instant::now();
        let (document, input) = (fingerprinted.document(), fingerprinted.input());
        let size = document.size();
        let index = if size <= IN_MEMORY_DOCUMENT_BYTES {
            let (index, outcome) = self.memory(document, input).await?;
            DocumentIndex::Memory(index, outcome)
        } else {
            let (index, outcome) = self.sealed(document, input, size).await?;
            DocumentIndex::Sealed(index, outcome)
        };
        Ok(Indexed {
            index,
            elapsed: started.elapsed(),
        })
    }

    async fn memory(
        &self,
        document: &Document,
        input: &InputFingerprint,
    ) -> Result<(MemoryQuadIndex, CacheOutcome), RunError> {
        self.cache
            .document_index(input, || async {
                let (table, writer) = Self::parse(document).await?;
                let index = writer
                    .finish()
                    .map_err(|source| document.memory_index_failed(source))?;
                Ok::<_, RunError>((index, table))
            })
            .await
            .map_err(|source| RunError::MemoryCache {
                path: document.path().to_owned(),
                source: Box::new(source),
            })
    }

    async fn sealed(
        &self,
        document: &Document,
        input: &InputFingerprint,
        size: u64,
    ) -> Result<(SealedQuadIndex, CacheOutcome), RunError> {
        let sorter = &self.sorter;
        self.cache
            .index(input, ResidencyLimit::default(), |destination| async move {
                let estimate = SortSpec::new(size / 64, size.saturating_mul(3));
                let mut writer =
                    GovernedQuadIndexWriter::new(sorter, estimate, GraphScope::Union, destination)
                        .await?;
                let mut source = TripleSource::open(document).await?;
                while let Some(triple) = source.next().await? {
                    writer.insert(Quad::new(triple, GraphName::Default)).await?;
                }
                Ok::<_, RunError>(writer.seal().await?)
            })
            .await
            .map_err(|source| RunError::Index {
                path: document.path().to_owned(),
                source: Box::new(source),
            })
    }
}
