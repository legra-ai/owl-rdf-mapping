use std::path::{Path, PathBuf};

use iri_rfc3987::Iri;
use owl_structural_model::EntityKind;
use rdf_structural_model::{GraphName, Quad, Subject, Term, Triple};

use crate::DeclaredKinds;
use crate::cache::{CacheBudget, CacheOutcome, DocumentEntry, IndexCache, InputFingerprint};
use crate::index::{GraphScope, IndexCodecError, MemoryQuadIndexWriter};
use crate::vocabulary::VocabularyTable;

fn iri(value: &str) -> Iri<String> {
    Iri::parse(value).expect("iri").to_owned()
}

fn writer(at: usize) -> MemoryQuadIndexWriter {
    let mut writer = MemoryQuadIndexWriter::new(GraphScope::Union);
    let triple = Triple::new(
        Subject::Iri(iri(&format!("urn:s{at}"))),
        iri("urn:p"),
        Term::Iri(iri("urn:o")),
    );
    writer
        .push(Quad::new(triple, GraphName::Default))
        .expect("push");
    writer
}

fn declarations(at: usize) -> VocabularyTable {
    let mut table = VocabularyTable::new();
    table.declare(
        &iri(&format!("urn:s{at}")),
        DeclaredKinds::empty().with(EntityKind::Class),
    );
    table
}

/// A temporary cache with `inputs` input files.
struct Fixture {
    directory: tempfile::TempDir,
    inputs: Vec<InputFingerprint>,
}

impl Fixture {
    async fn new(inputs: usize) -> Self {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut fingerprints = Vec::new();
        for at in 0..inputs {
            let input = directory.path().join(format!("input{at}.rdf"));
            async_fs_io::write_bytes(&input, format!("input {at}").as_bytes())
                .await
                .expect("write");
            fingerprints.push(InputFingerprint::of(&input).await.expect("fingerprint"));
        }
        Self {
            directory,
            inputs: fingerprints,
        }
    }

    fn cache_directory(&self) -> PathBuf {
        self.directory.path().join("cache")
    }

    fn pack(&self) -> PathBuf {
        self.cache_directory().join("documents.pack")
    }

    async fn cache(&self, budget: CacheBudget) -> IndexCache {
        IndexCache::open(self.cache_directory(), budget)
            .await
            .expect("cache")
    }

    /// The declarations of input `at`, built on a miss.
    async fn declarations(&self, cache: &IndexCache, at: usize) -> CacheOutcome {
        let (table, outcome) = cache
            .document_declarations(&self.inputs[at], || async move {
                let image = writer(at).into_image()?;
                Ok::<_, IndexCodecError>(DocumentEntry::new(declarations(at), image))
            })
            .await
            .expect("declarations");
        assert_eq!(table, declarations(at));
        outcome
    }

    /// The index of input `at`, built on a miss.
    async fn index(&self, cache: &IndexCache, at: usize) -> CacheOutcome {
        let (index, outcome) = cache
            .document_index(&self.inputs[at], || async move {
                Ok::<_, IndexCodecError>((writer(at).finish()?, declarations(at)))
            })
            .await
            .expect("index");
        assert_eq!(
            index.to_image().expect("image"),
            writer(at).into_image().expect("image")
        );
        outcome
    }
}

async fn files(directory: &Path) -> Vec<String> {
    let mut reader = async_fs_io::DirectoryReader::open(directory)
        .await
        .expect("dir");
    let mut names = Vec::new();
    while let Some(entry) = reader.next().await.expect("entry") {
        names.push(
            entry
                .path()
                .file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned(),
        );
    }
    names.sort();
    names
}

async fn len(path: &Path) -> u64 {
    async_fs_io::metadata(path).await.expect("metadata").len()
}

#[tokio::test]
async fn every_document_entry_shares_one_pack_that_a_new_cache_reads_back() {
    let fixture = Fixture::new(3).await;
    let cache = fixture.cache(CacheBudget::default()).await;
    for at in 0..3 {
        assert_eq!(fixture.declarations(&cache, at).await, CacheOutcome::Miss);
    }
    assert_eq!(files(&fixture.cache_directory()).await, ["documents.pack"]);
    let reopened = fixture.cache(CacheBudget::default()).await;
    for at in 0..3 {
        assert_eq!(fixture.index(&reopened, at).await, CacheOutcome::Hit);
        assert_eq!(fixture.declarations(&reopened, at).await, CacheOutcome::Hit);
    }
}

#[tokio::test]
async fn a_torn_tail_is_cut_off_and_the_records_before_it_still_hit() {
    let fixture = Fixture::new(2).await;
    let cache = fixture.cache(CacheBudget::default()).await;
    fixture.declarations(&cache, 0).await;
    let whole = len(&fixture.pack()).await;
    fixture.declarations(&cache, 1).await;
    let mut bytes = async_fs_io::read_bounded(fixture.pack(), 1 << 20)
        .await
        .expect("read");
    // The second record, torn by a crash halfway through its write.
    bytes.truncate(usize::try_from(whole).expect("small") + 40);
    async_fs_io::write_bytes(fixture.pack(), &bytes)
        .await
        .expect("tear");
    let reopened = fixture.cache(CacheBudget::default()).await;
    assert_eq!(fixture.index(&reopened, 0).await, CacheOutcome::Hit);
    assert_eq!(
        len(&fixture.pack()).await,
        whole,
        "the torn tail is cut off"
    );
    assert_eq!(fixture.index(&reopened, 1).await, CacheOutcome::Miss);
    let again = fixture.cache(CacheBudget::default()).await;
    assert_eq!(fixture.index(&again, 0).await, CacheOutcome::Hit);
    assert_eq!(fixture.index(&again, 1).await, CacheOutcome::Hit);
}

#[tokio::test]
async fn a_foreign_file_at_the_pack_path_is_replaced() {
    let fixture = Fixture::new(1).await;
    async_fs_io::ensure_dir(&fixture.cache_directory())
        .await
        .expect("dir");
    async_fs_io::write_bytes(fixture.pack(), b"not a pack at all")
        .await
        .expect("write");
    let cache = fixture.cache(CacheBudget::default()).await;
    assert_eq!(fixture.declarations(&cache, 0).await, CacheOutcome::Miss);
    let reopened = fixture.cache(CacheBudget::default()).await;
    assert_eq!(fixture.declarations(&reopened, 0).await, CacheOutcome::Hit);
}

#[tokio::test]
async fn eviction_rewrites_the_pack_without_the_oldest_records() {
    let fixture = Fixture::new(3).await;
    let budget = CacheBudget::try_new(2, 1 << 30).expect("budget");
    let cache = fixture.cache(budget).await;
    fixture.declarations(&cache, 0).await;
    let one = len(&fixture.pack()).await;
    fixture.declarations(&cache, 1).await;
    fixture.declarations(&cache, 2).await;
    let reopened = fixture.cache(budget).await;
    assert_eq!(fixture.declarations(&reopened, 2).await, CacheOutcome::Hit);
    assert_eq!(fixture.declarations(&reopened, 1).await, CacheOutcome::Hit);
    assert!(
        len(&fixture.pack()).await < 3 * one,
        "the evicted record's bytes are gone"
    );
    assert_eq!(fixture.declarations(&reopened, 0).await, CacheOutcome::Miss);
    assert_eq!(files(&fixture.cache_directory()).await, ["documents.pack"]);
}

#[tokio::test]
async fn a_rebuilt_record_reclaims_the_damaged_one() {
    let fixture = Fixture::new(1).await;
    let cache = fixture.cache(CacheBudget::default()).await;
    fixture.declarations(&cache, 0).await;
    let whole = len(&fixture.pack()).await;
    let mut bytes = async_fs_io::read_bounded(fixture.pack(), 1 << 20)
        .await
        .expect("read");
    // A byte of the declaration table, which follows the record header.
    bytes[8 + 72 + 4] ^= 1;
    async_fs_io::write_bytes(fixture.pack(), &bytes)
        .await
        .expect("damage");
    assert_eq!(fixture.declarations(&cache, 0).await, CacheOutcome::Miss);
    assert_eq!(
        len(&fixture.pack()).await,
        whole,
        "the damaged record is dropped"
    );
    let reopened = fixture.cache(CacheBudget::default()).await;
    assert_eq!(fixture.declarations(&reopened, 0).await, CacheOutcome::Hit);
}
