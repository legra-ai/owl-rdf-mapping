use std::path::Path;

use iri_rfc3987::Iri;
use owl_structural_model::EntityKind;
use rdf_structural_model::{GraphName, Quad, Subject, Term, Triple};

use super::{
    CacheBudget, CacheKey, CacheOutcome, CachePurpose, DocumentEntry, IndexCache, InputFingerprint,
};
use crate::DeclaredKinds;
use crate::index::{
    GovernedIndexError, GraphScope, IndexCodecError, MemoryQuadIndexWriter, ResidencyLimit,
    SealedQuadIndex,
};
use crate::vocabulary::VocabularyTable;

async fn fingerprint(path: &Path) -> InputFingerprint {
    InputFingerprint::of(path).await.expect("fingerprint")
}

async fn key(path: &Path) -> CacheKey {
    CacheKey::derive(&fingerprint(path).await, CachePurpose::Index)
}

#[tokio::test]
async fn key_tracks_content_edges_size_and_purpose() {
    let directory = tempfile::tempdir().expect("tempdir");
    let input = directory.path().join("input.rdf");
    let body = vec![b'x'; 5000];
    async_fs_io::write_bytes(&input, &body)
        .await
        .expect("write");
    let first = key(&input).await;
    assert_eq!(first, key(&input).await, "stable for an unchanged file");
    let fingerprint = InputFingerprint::of(&input).await.expect("fingerprint");
    assert_eq!(fingerprint.edges.head().len(), 1000);
    assert_eq!(fingerprint.edges.tail().len(), 1000);
    assert_ne!(
        first,
        CacheKey::derive(&fingerprint, CachePurpose::Declarations)
    );
    let mut changed = body.clone();
    changed[4999] = b'y';
    async_fs_io::write_bytes(&input, &changed)
        .await
        .expect("write");
    assert_ne!(first, key(&input).await, "a changed tail changes the key");
    async_fs_io::write_bytes(&input, b"tiny")
        .await
        .expect("write");
    let tiny = InputFingerprint::of(&input).await.expect("fingerprint");
    assert_eq!(tiny.edges.head(), b"tiny");
}

async fn empty_run(
    destination: crate::index::RunDestination,
) -> Result<SealedQuadIndex, crate::index::GovernedIndexError> {
    // Seal a one-record run at the destination.
    let mut writer = crate::index::run::RunWriter::create(&partial(destination.path()))
        .await
        .expect("create");
    writer
        .append(crate::index::IndexKey::sample())
        .await
        .expect("append");
    writer.finish().await.expect("finish");
    async_fs_io::rename(partial(destination.path()), destination.path())
        .await
        .expect("rename");
    SealedQuadIndex::open(destination.path(), ResidencyLimit::default()).await
}

fn partial(path: &Path) -> std::path::PathBuf {
    path.with_extension("partial")
}

#[tokio::test]
async fn second_lookup_hits_and_eviction_is_bounded() {
    let directory = tempfile::tempdir().expect("tempdir");
    let cache = IndexCache::open(
        directory.path().join("cache"),
        CacheBudget::try_new(2, 1 << 30).expect("budget"),
    )
    .await
    .expect("cache");
    let mut inputs = Vec::new();
    for at in 0..4 {
        let input = directory.path().join(format!("input{at}.rdf"));
        async_fs_io::write_bytes(&input, format!("input {at}").as_bytes())
            .await
            .expect("write");
        inputs.push(input);
    }
    let (_, outcome) = cache
        .index(
            &fingerprint(&inputs[0]).await,
            ResidencyLimit::default(),
            empty_run,
        )
        .await
        .expect("build");
    assert_eq!(outcome, CacheOutcome::Miss);
    let (_, outcome) = cache
        .index(
            &fingerprint(&inputs[0]).await,
            ResidencyLimit::default(),
            |_| async {
                panic!("a hit must not build");
                #[allow(unreachable_code)]
                Err::<SealedQuadIndex, GovernedIndexError>(GovernedIndexError::Corrupt(
                    "unreachable",
                ))
            },
        )
        .await
        .expect("hit");
    assert_eq!(outcome, CacheOutcome::Hit);
    for input in &inputs[1..] {
        cache
            .index(
                &fingerprint(input).await,
                ResidencyLimit::default(),
                empty_run,
            )
            .await
            .expect("build");
    }
    let mut published = 0;
    let mut reader = async_fs_io::DirectoryReader::open(cache.directory())
        .await
        .expect("dir");
    while reader.next().await.expect("entry").is_some() {
        published += 1;
    }
    assert_eq!(published, 2);
    assert!(
        cache
            .lookup(key(&inputs[3]).await, CachePurpose::Index)
            .await
            .expect("lookup")
            .is_some()
    );
    assert!(CacheBudget::try_new(0, 1).is_err());
}

fn sample_triple() -> Triple {
    Triple::new(
        Subject::Iri(Iri::parse("urn:s").expect("iri").to_owned()),
        Iri::parse("urn:p").expect("iri").to_owned(),
        Term::Iri(Iri::parse("urn:o").expect("iri").to_owned()),
    )
}

fn sample_writer() -> MemoryQuadIndexWriter {
    let mut writer = MemoryQuadIndexWriter::new(GraphScope::Union);
    writer
        .push(Quad::new(sample_triple(), GraphName::Default))
        .expect("push");
    writer
}

fn sample_declarations() -> VocabularyTable {
    let mut declarations = VocabularyTable::new();
    declarations.declare(
        &Iri::parse("urn:s").expect("iri").to_owned(),
        DeclaredKinds::empty().with(EntityKind::Class),
    );
    declarations
}

#[tokio::test]
async fn document_entries_serve_both_sections_and_damaged_ones_are_rebuilt() {
    let directory = tempfile::tempdir().expect("tempdir");
    let cache = IndexCache::open(directory.path().join("cache"), CacheBudget::default())
        .await
        .expect("cache");
    let input = directory.path().join("input.rdf");
    async_fs_io::write_bytes(&input, b"input")
        .await
        .expect("write");
    let fingerprint = InputFingerprint::of(&input).await.expect("fingerprint");
    let entry = || async {
        let image = sample_writer().into_image()?;
        Ok::<_, IndexCodecError>(DocumentEntry::new(sample_declarations(), image))
    };
    let (declarations, outcome) = cache
        .document_declarations(&fingerprint, entry)
        .await
        .expect("build");
    assert_eq!(
        (declarations, outcome),
        (sample_declarations(), CacheOutcome::Miss)
    );
    let (declarations, outcome) = cache
        .document_declarations(&fingerprint, || async {
            panic!("a hit must not build");
            #[allow(unreachable_code)]
            entry().await
        })
        .await
        .expect("hit");
    assert_eq!(
        (declarations, outcome),
        (sample_declarations(), CacheOutcome::Hit)
    );
    let index =
        || async { Ok::<_, IndexCodecError>((sample_writer().finish()?, sample_declarations())) };
    let (loaded, outcome) = cache
        .document_index(&fingerprint, || async {
            panic!("a hit must not build");
            #[allow(unreachable_code)]
            index().await
        })
        .await
        .expect("hit");
    assert_eq!(outcome, CacheOutcome::Hit);
    assert_eq!(
        loaded.to_image().expect("image"),
        sample_writer().into_image().expect("image")
    );
    let stored = cache.path(
        CacheKey::derive(&fingerprint, CachePurpose::Document),
        CachePurpose::Document,
    );
    let mut bytes = async_fs_io::read_bounded(&stored, 1 << 20)
        .await
        .expect("read");
    // A byte of the index image, which leads the entry.
    bytes[10] ^= 1;
    async_fs_io::write_bytes(&stored, &bytes)
        .await
        .expect("damage");
    let (_, outcome) = cache
        .document_declarations(&fingerprint, entry)
        .await
        .expect("declarations of a damaged index image still read");
    assert_eq!(
        outcome,
        CacheOutcome::Hit,
        "the declarations section is intact"
    );
    let (_, outcome) = cache
        .document_index(&fingerprint, index)
        .await
        .expect("rebuild");
    assert_eq!(
        outcome,
        CacheOutcome::Miss,
        "the damaged index image is rebuilt"
    );
    let (_, outcome) = cache
        .document_index(&fingerprint, index)
        .await
        .expect("hit");
    assert_eq!(outcome, CacheOutcome::Hit);
}
