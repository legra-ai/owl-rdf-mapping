//! Parse each document once into its cached quad index and declaration
//! table.
use std::path::Path;
use std::sync::Arc;

use owl_rdf_mapping::cache::{CacheBudget, CacheOutcome, IndexCache};
use owl_rdf_mapping::index::{
    GovernedQuadIndexWriter, GraphScope, QuadIndexWriter, ResidencyLimit, SealedQuadIndex,
};
use owl_rdf_mapping::vocabulary::VocabularyTable;
use rdf_structural_model::{GraphName, Quad};
use sort_governor::{MemoryPressure, SortSpec, SorterConfig, SorterHandle, StaticPressure};

use crate::corpus::Document;
use crate::error::RunError;
use crate::parse::TripleSource;

/// Memory the sort governor may plan with.
const SORT_MEMORY_BYTES: u64 = 1 << 30;

/// The cache and the sort governor every document is indexed through.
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

    /// The document's declaration table, building its index in the same
    /// parse when the cache holds neither.
    pub async fn declarations(
        &self,
        document: &Document,
    ) -> Result<(VocabularyTable, CacheOutcome), RunError> {
        let mut parsed = VocabularyTable::new();
        let (_, indexed) = self.index(document, Some(&mut parsed)).await?;
        let table = self
            .cache
            .vocabulary(document.path(), || async {
                if indexed == CacheOutcome::Miss {
                    return Ok(parsed);
                }
                let mut table = VocabularyTable::new();
                let mut source = TripleSource::open(document).await?;
                while let Some(triple) = source.next().await? {
                    table.observe(&triple);
                }
                Ok::<_, RunError>(table)
            })
            .await
            .map_err(|error| RunError::Vocabulary {
                path: document.path().to_owned(),
                message: error.to_string(),
            })?;
        Ok(table)
    }

    /// The document's sealed index, built on a miss by one parse that also
    /// observes every triple into `table` when given.
    pub async fn index(
        &self,
        document: &Document,
        mut table: Option<&mut VocabularyTable>,
    ) -> Result<(SealedQuadIndex, CacheOutcome), RunError> {
        let sorter = &self.sorter;
        self.cache
            .index(
                document.path(),
                ResidencyLimit::default(),
                |destination| async move {
                    let size = TripleSource::size(document).await.unwrap_or(0);
                    let estimate = SortSpec::new(size / 64, size.saturating_mul(3));
                    let mut writer = GovernedQuadIndexWriter::new(
                        sorter,
                        estimate,
                        GraphScope::Union,
                        destination,
                    )
                    .await?;
                    let mut source = TripleSource::open(document).await?;
                    while let Some(triple) = source.next().await? {
                        if let Some(table) = table.as_deref_mut() {
                            table.observe(&triple);
                        }
                        writer.insert(Quad::new(triple, GraphName::Default)).await?;
                    }
                    Ok::<_, RunError>(writer.seal().await?)
                },
            )
            .await
            .map_err(|source| RunError::Index {
                path: document.path().to_owned(),
                source: Box::new(source),
            })
    }
}
