//! The default index: sorted by sort-governor, sealed into a run file.
use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use rdf_structural_model::Quad;
use sort_governor::{SortSession, SortSpec, SorterHandle};

use super::run::RunWriter;
use super::{
    GovernedIndexError, GraphScope, IndexEntry, IndexKey, QuadIndexWriter, ResidencyLimit,
    SealedQuadIndex,
};

/// Where and how a governed index is sealed.
#[derive(Debug, Clone)]
pub struct RunDestination {
    path: PathBuf,
    residency: ResidencyLimit,
}

impl RunDestination {
    /// Seal into `path`, replacing any file there atomically.
    #[must_use]
    pub fn new(path: PathBuf, residency: ResidencyLimit) -> Self {
        Self { path, residency }
    }

    /// The sealed run path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn partial(&self) -> PathBuf {
        let mut name = self.path.file_name().unwrap_or_default().to_owned();
        name.push(format!(".{}.partial", uuid::Uuid::new_v4()));
        self.path.with_file_name(name)
    }
}

/// A [`QuadIndexWriter`] whose sort is planned and admitted by a process-wide
/// [`SorterHandle`]: in memory when small, spilled to disk otherwise.
///
/// Sealing streams the sorted keys into a run file written under a unique
/// temporary name and renamed into place, so a reader never observes a
/// partially written run.
pub struct GovernedQuadIndexWriter {
    scope: GraphScope,
    session: SortSession<IndexKey, IndexKey>,
    destination: RunDestination,
}

impl GovernedQuadIndexWriter {
    /// Admit a sort of about `estimate` through `sorter`.
    ///
    /// # Errors
    /// Returns the governor's admission failure.
    pub async fn new(
        sorter: &SorterHandle,
        estimate: SortSpec,
        scope: GraphScope,
        destination: RunDestination,
    ) -> Result<Self, GovernedIndexError> {
        let lease = sorter
            .submit(estimate.with_dedup(true).labelled("owl-rdf-mapping-index"))
            .await?;
        Ok(Self {
            scope,
            session: lease.into_session(true),
            destination,
        })
    }

    async fn push(&mut self, entry: &IndexEntry) -> Result<(), GovernedIndexError> {
        let key = IndexKey::of(entry)?;
        let size = 2 * (key.byte_len() + std::mem::size_of::<IndexKey>());
        self.session.push_with_size(key.clone(), key, size).await?;
        Ok(())
    }
}

impl QuadIndexWriter for GovernedQuadIndexWriter {
    type Error = GovernedIndexError;
    type Index = SealedQuadIndex;

    async fn insert(&mut self, quad: Quad) -> Result<(), Self::Error> {
        let (triple, graph) = quad.into_parts();
        let (own, backlink) = IndexEntry::of(Quad::new(triple, self.scope.place(graph)));
        self.push(&own).await?;
        if let Some(backlink) = backlink {
            self.push(&backlink).await?;
        }
        Ok(())
    }

    async fn seal(mut self) -> Result<Self::Index, Self::Error> {
        let mut sorted = self.session.finish().await?;
        let partial = self.destination.partial();
        let written = async {
            let mut writer = RunWriter::create(&partial).await?;
            while let Some(key) = sorted.next().await {
                writer.append(key?).await?;
            }
            writer.finish().await
        }
        .await;
        sorted.close().await?;
        if let Err(error) = written {
            async_fs_io::remove_if_exists(&partial).await?;
            return Err(error);
        }
        async_fs_io::rename(&partial, self.destination.path()).await?;
        SealedQuadIndex::open(self.destination.path(), self.destination.residency).await
    }
}
