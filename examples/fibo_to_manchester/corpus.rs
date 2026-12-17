//! The RDF/XML documents of a FIBO checkout.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_fs_io::{DirectoryEntryKind, DirectoryReader};
use iri_rfc3987::Iri;
use owl_rdf_mapping::cache::InputFingerprint;
use owl_rdf_mapping::index::IndexCodecError;

use crate::error::RunError;

/// One RDF/XML document of the corpus.
#[derive(Debug, Clone)]
pub struct Document {
    path: PathBuf,
    relative: PathBuf,
    size: u64,
}

impl Document {
    /// The failure of interning this document into memory.
    pub fn memory_index_failed(&self, source: IndexCodecError) -> RunError {
        RunError::MemoryIndex {
            path: self.path.clone(),
            source,
        }
    }

    /// Size in bytes when discovered.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Absolute path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The document's base IRI: its `file:` URL.
    pub fn base(&self) -> Iri<String> {
        Iri::parse_owned(format!("file://{}", self.path.display()))
            .unwrap_or_else(|_| Self::scope_iri(&self.relative))
    }

    /// A blank-node scope unique to this document.
    pub fn scope(&self) -> Iri<String> {
        Self::scope_iri(&self.relative)
    }

    fn scope_iri(relative: &Path) -> Iri<String> {
        let hash = blake3::hash(relative.as_os_str().as_encoded_bytes());
        Iri::parse_owned(format!("urn:fibo-document:{}", hash.to_hex()))
            .expect("a hex URN is an absolute IRI")
    }

    /// Where its Manchester rendering is written below `output`.
    pub fn output(&self, output: &Path) -> PathBuf {
        output.join(self.relative.with_extension("omn"))
    }

    /// Scheduling order: largest first, so the biggest documents (the
    /// critical path of a pass) start before the pool fills with small
    /// ones; ties by path, for a stable order.
    fn schedule(&self, other: &Self) -> std::cmp::Ordering {
        other
            .size
            .cmp(&self.size)
            .then_with(|| self.relative.cmp(&other.relative))
    }

    /// This document with the cache fingerprint taken of it.
    pub fn fingerprinted(self, input: InputFingerprint) -> Fingerprinted {
        Fingerprinted {
            document: self,
            input: Arc::new(input),
        }
    }
}

/// A document with the cache fingerprint pass 1 took of it, so pass 2
/// finds its cached index without fingerprinting it again.
#[derive(Debug, Clone)]
pub struct Fingerprinted {
    document: Document,
    input: Arc<InputFingerprint>,
}

impl Fingerprinted {
    /// The document.
    pub fn document(&self) -> &Document {
        &self.document
    }

    /// Its cache fingerprint.
    pub fn input(&self) -> &InputFingerprint {
        &self.input
    }

    /// Put `documents` in scheduling order.
    pub fn schedule(documents: &mut [Self]) {
        documents.sort_by(|left, right| left.document.schedule(&right.document));
    }
}

/// Every `*.rdf` document below a root, largest first, in a stable order.
#[derive(Debug, Clone)]
pub struct Corpus {
    // bounded: one path per document of the checkout (hundreds for FIBO).
    documents: Arc<[Document]>,
}

impl Corpus {
    /// Walk `root` with one directory entry in flight.
    pub async fn discover(root: &Path) -> Result<Self, RunError> {
        let root = async_fs_io::canonicalize(root).await?;
        // bounded: directories of the checkout, then its documents.
        let (mut pending, mut documents) = (vec![root.clone()], Vec::new());
        while let Some(directory) = pending.pop() {
            let mut reader = DirectoryReader::open(&directory).await?;
            while let Some(entry) = reader.next().await? {
                let hidden = entry.name().to_string_lossy().starts_with('.');
                match entry.kind() {
                    DirectoryEntryKind::Directory if !hidden => {
                        pending.push(entry.path().to_owned())
                    }
                    DirectoryEntryKind::File
                        if entry
                            .path()
                            .extension()
                            .is_some_and(|extension| extension == "rdf") =>
                    {
                        let path = entry.path().to_owned();
                        let relative = path.strip_prefix(&root).unwrap_or(&path).to_owned();
                        let size = async_fs_io::metadata(&path).await?.len();
                        documents.push(Document {
                            path,
                            relative,
                            size,
                        });
                    }
                    _ => {}
                }
            }
        }
        documents.sort_by(Document::schedule);
        Ok(Self {
            documents: documents.into(),
        })
    }

    /// Create every directory the documents' renderings go to below
    /// `output`, each once.
    pub async fn prepare_output(&self, output: &Path) -> Result<(), RunError> {
        // bounded: one path per directory of the checkout.
        let mut directories: Vec<PathBuf> = self
            .documents
            .iter()
            .filter_map(|document| document.output(output).parent().map(Path::to_owned))
            .collect();
        directories.sort_unstable();
        directories.dedup();
        for directory in directories {
            async_fs_io::ensure_dir(&directory).await?;
        }
        Ok(())
    }

    /// Number of documents.
    pub fn len(&self) -> usize {
        self.documents.len()
    }

    /// The documents.
    pub fn documents(&self) -> &Arc<[Document]> {
        &self.documents
    }
}
