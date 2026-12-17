use std::sync::Arc;

use futures_util::{StreamExt, TryStreamExt};
use iri_rfc3987::Iri;
use rdf_structural_model::{BlankNodeId, GraphName, Quad, Subject, Term, Triple};
use sort_governor::{MemoryPressure, SortSpec, SorterConfig, SorterHandle, StaticPressure};

use crate::encode::{OWL, RDF, RDFS, iri};
use crate::index::{
    EntryOrdinal, GovernedIndexError, GovernedQuadIndexWriter, GraphScope, IndexEntry,
    MemoryQuadIndexWriter, QuadIndex, QuadIndexWriter, ResidencyLimit, RunDestination,
    SealedQuadIndex,
};

fn named(local: &str) -> Subject {
    Subject::Iri(iri("http://example.org/", local))
}

fn blank(label: String) -> Subject {
    Subject::BlankNode(BlankNodeId::try_new(iri("urn:scope:", "a"), label).expect("label"))
}

fn object(subject: &Subject) -> Term {
    match subject {
        Subject::Iri(value) => Term::Iri(value.clone()),
        Subject::BlankNode(value) => Term::BlankNode(value.clone()),
        Subject::Extension(never) => match *never {},
    }
}

/// A shuffled dataset large enough for many sparse-index strides.
fn quads() -> Vec<Quad> {
    let graphs = [
        GraphName::Default,
        GraphName::Iri(iri("http://example.org/", "g")),
    ];
    let mut quads = Vec::new();
    for at in 0..700_u32 {
        let class = named(&format!("C{at}"));
        let restriction = blank(format!("r{at}"));
        let graph = graphs[(at % 2) as usize].clone();
        for triple in [
            Triple::new(
                class.clone(),
                iri(RDF, "type"),
                Term::Iri(iri(OWL, "Class")),
            ),
            Triple::new(class.clone(), iri(RDFS, "subClassOf"), object(&restriction)),
            Triple::new(
                restriction.clone(),
                iri(RDF, "type"),
                Term::Iri(iri(OWL, "Restriction")),
            ),
            Triple::new(
                restriction.clone(),
                iri(OWL, "onProperty"),
                object(&named("p")),
            ),
            Triple::new(
                blank(format!("d{at}")),
                iri(OWL, "annotatedSource"),
                object(&class),
            ),
        ] {
            quads.push(Quad::new(triple, graph.clone()));
        }
    }
    // Deterministic shuffle, with every quad repeated once.
    let len = quads.len();
    (0..2 * len)
        .map(|at| quads[(at * 7919) % len].clone())
        .collect()
}

fn sorter() -> SorterHandle {
    let pressure: Arc<dyn MemoryPressure> = Arc::new(StaticPressure::new(1 << 30, 0));
    SorterHandle::spawn(
        SorterConfig::from_fd_limit(256),
        160,
        pressure,
        std::env::temp_dir().join("owl-rdf-mapping-index-tests"),
    )
}

async fn governed(path: std::path::PathBuf, residency: ResidencyLimit) -> SealedQuadIndex {
    let mut writer = GovernedQuadIndexWriter::new(
        &sorter(),
        SortSpec::new(7000, 7000 * 200),
        GraphScope::PerGraph,
        RunDestination::new(path, residency),
    )
    .await
    .expect("admitted");
    for quad in quads() {
        writer.insert(quad).await.expect("insert");
    }
    writer.seal().await.expect("seal")
}

async fn reference() -> crate::index::MemoryQuadIndex {
    let mut writer = MemoryQuadIndexWriter::new(GraphScope::PerGraph);
    for quad in quads() {
        writer.insert(quad).await.expect("insert");
    }
    writer.seal().await.expect("seal")
}

async fn entries<I: QuadIndex>(stream: I::Entries<'_>) -> Vec<IndexEntry>
where
    I::Error: std::fmt::Debug,
{
    stream
        .map(|entry| entry.expect("entry").to_entry())
        .collect()
        .await
}

async fn assert_same<I: QuadIndex>(index: &I, expected: &crate::index::MemoryQuadIndex)
where
    I::Error: std::fmt::Debug,
{
    let graphs: Vec<GraphName> = index
        .graphs()
        .await
        .expect("graphs")
        .try_collect()
        .await
        .expect("graphs");
    let expected_graphs: Vec<GraphName> = expected
        .graphs()
        .await
        .expect("graphs")
        .try_collect()
        .await
        .expect("graphs");
    assert_eq!(graphs, expected_graphs);
    for graph in &graphs {
        let all = entries::<I>(index.roots(graph).await.expect("roots")).await;
        let want =
            entries::<crate::index::MemoryQuadIndex>(expected.roots(graph).await.expect("roots"))
                .await;
        assert_eq!(all, want);
        for subject in [
            named("C0"),
            named("C1"),
            named("C699"),
            blank("r42".to_owned()),
            named("absent"),
        ] {
            let got = entries::<I>(index.group(graph, &subject).await.expect("group")).await;
            let want = entries::<crate::index::MemoryQuadIndex>(
                expected.group(graph, &subject).await.expect("group"),
            )
            .await;
            assert_eq!(got, want, "group of {subject:?} in {graph:?}");
            let got =
                entries::<I>(index.backlinks(graph, &subject).await.expect("backlinks")).await;
            let want = entries::<crate::index::MemoryQuadIndex>(
                expected
                    .backlinks(graph, &subject)
                    .await
                    .expect("backlinks"),
            )
            .await;
            assert_eq!(got, want, "backlinks of {subject:?} in {graph:?}");
            assert!(
                got.iter()
                    .all(|entry| matches!(entry.edge(), crate::index::IndexEdge::AnnotatedBy(_)))
            );
            let grouped = entries::<I>(index.group(graph, &subject).await.expect("group")).await;
            let tail: Vec<_> = grouped
                .into_iter()
                .filter(|entry| matches!(entry.edge(), crate::index::IndexEdge::AnnotatedBy(_)))
                .collect();
            assert_eq!(got, tail, "backlinks are the group's descriptor tail");
            assert_same_outgoing(index, expected, graph, &subject).await;
        }
    }
}

/// Every probe shape answers like the reference, and like filtering the
/// group's outgoing edges.
async fn assert_same_outgoing<I: QuadIndex>(
    index: &I,
    expected: &crate::index::MemoryQuadIndex,
    graph: &GraphName,
    subject: &Subject,
) where
    I::Error: std::fmt::Debug,
{
    let (typing, sub_class) = (iri(RDF, "type"), iri(RDFS, "subClassOf"));
    let (class, restriction) = (Term::Iri(iri(OWL, "Class")), object(&blank("r1".into())));
    let absent = Term::Iri(iri("http://example.org/", "absent"));
    let probes: [(Option<&Iri<String>>, Option<&Term>); 6] = [
        (None, None),
        (Some(&typing), None),
        (Some(&typing), Some(&class)),
        (Some(&sub_class), Some(&restriction)),
        (None, Some(&class)),
        (Some(&typing), Some(&absent)),
    ];
    let group = entries::<I>(index.group(graph, subject).await.expect("group")).await;
    for (predicate, object) in probes {
        let got = entries::<I>(
            index
                .outgoing(graph, subject, predicate, object)
                .await
                .expect("outgoing"),
        )
        .await;
        let want = entries::<crate::index::MemoryQuadIndex>(
            expected
                .outgoing(graph, subject, predicate, object)
                .await
                .expect("outgoing"),
        )
        .await;
        assert_eq!(got, want, "{predicate:?} {object:?} of {subject:?}");
        let filtered: Vec<_> = group
            .iter()
            .filter(|entry| match entry.edge() {
                crate::index::IndexEdge::Outgoing {
                    predicate: p,
                    object: o,
                } => predicate.is_none_or(|v| v == p) && object.is_none_or(|v| v == o),
                crate::index::IndexEdge::AnnotatedBy(_) => false,
            })
            .cloned()
            .collect();
        assert_eq!(got, filtered, "{predicate:?} {object:?} of {subject:?}");
    }
}

#[tokio::test]
async fn disk_and_resident_runs_answer_like_the_reference() {
    let directory = tempfile::tempdir().expect("tempdir");
    let expected = reference().await;
    let disk = governed(directory.path().join("disk.run"), ResidencyLimit::DISK).await;
    assert!(disk.disk_path().is_some());
    assert_same(&disk, &expected).await;
    let resident = governed(
        directory.path().join("memory.run"),
        ResidencyLimit::default(),
    )
    .await;
    assert!(resident.disk_path().is_none());
    assert_same(&resident, &expected).await;
}

#[tokio::test]
async fn sealing_leaves_no_partial_file_and_reopens() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("index.run");
    drop(governed(path.clone(), ResidencyLimit::DISK).await);
    let mut names = Vec::new();
    let mut reader = async_fs_io::DirectoryReader::open(directory.path())
        .await
        .expect("dir");
    while let Some(entry) = reader.next().await.expect("entry") {
        names.push(entry.name().to_string_lossy().into_owned());
    }
    assert_eq!(names, vec!["index.run".to_owned()]);
    let reopened = SealedQuadIndex::open(&path, ResidencyLimit::DISK)
        .await
        .expect("open");
    assert_same(&reopened, &reference().await).await;
}

#[tokio::test]
async fn truncated_or_foreign_files_are_refused() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("index.run");
    drop(governed(path.clone(), ResidencyLimit::DISK).await);
    let bytes = async_fs_io::read_bounded(&path, 1 << 24)
        .await
        .expect("read");
    let truncated = directory.path().join("truncated.run");
    async_fs_io::write_bytes(&truncated, &bytes[..bytes.len() - 3])
        .await
        .expect("write");
    assert!(matches!(
        SealedQuadIndex::open(&truncated, ResidencyLimit::DISK).await,
        Err(GovernedIndexError::Corrupt(_))
    ));
    let foreign = directory.path().join("foreign.run");
    async_fs_io::write_bytes(&foreign, &[0; 64])
        .await
        .expect("write");
    assert!(matches!(
        SealedQuadIndex::open(&foreign, ResidencyLimit::DISK).await,
        Err(GovernedIndexError::Corrupt(_))
    ));
}

#[tokio::test]
async fn a_run_torn_inside_its_body_fails_its_digest() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("index.run");
    drop(governed(path.clone(), ResidencyLimit::DISK).await);
    let mut bytes = async_fs_io::read_bounded(&path, 1 << 24)
        .await
        .expect("read");
    // A record byte past the header: the footer still parses.
    bytes[20] ^= 0xff;
    let torn = directory.path().join("torn.run");
    async_fs_io::write_bytes(&torn, &bytes)
        .await
        .expect("write");
    assert!(matches!(
        SealedQuadIndex::open(&torn, ResidencyLimit::DISK).await,
        Err(GovernedIndexError::Corrupt("run digest"))
    ));
}

#[tokio::test]
async fn a_memory_index_image_reads_back_and_refuses_damage() {
    let expected = reference().await;
    let image = expected.to_image().expect("image").as_bytes().to_vec();
    let restored = crate::index::MemoryQuadIndex::from_image(&image).expect("reads back");
    assert_same(&restored, &expected).await;
    assert_eq!(restored.to_image().expect("image").as_bytes(), image);
    for at in [0, image.len() / 2, image.len() - 1] {
        let mut damaged = image.clone();
        damaged[at] ^= 1;
        assert!(crate::index::MemoryQuadIndex::from_image(&damaged).is_err());
    }
    assert!(crate::index::MemoryQuadIndex::from_image(&image[..image.len() - 1]).is_err());
}

#[tokio::test]
async fn an_unsealed_writer_images_as_its_sealed_index_does() {
    let mut writer = MemoryQuadIndexWriter::new(GraphScope::PerGraph);
    for quad in quads() {
        writer.insert(quad).await.expect("insert");
    }
    let sealed = reference().await.to_image().expect("image");
    assert_eq!(writer.into_image().expect("image"), sealed);
}

/// Every entry of the default graph is found at its ordinal and carries it.
async fn assert_ordinals<I: QuadIndex>(index: &I) -> Vec<IndexEntry>
where
    I::Error: std::fmt::Debug,
{
    let ordinals = index.ordinals(&GraphName::Default).await.expect("ordinals");
    assert!(!ordinals.is_empty());
    assert!(ordinals.end <= index.entry_count());
    let mut entries = Vec::new();
    for position in ordinals.clone() {
        let ordinal = EntryOrdinal::new(position);
        let entry = index
            .entry_at(ordinal)
            .await
            .expect("read")
            .expect("stored");
        assert_eq!(entry.ordinal(), ordinal);
        entries.push(entry.to_entry());
    }
    let past = EntryOrdinal::new(index.entry_count());
    assert!(index.entry_at(past).await.expect("read").is_none());
    entries
}

#[tokio::test]
async fn every_entry_has_the_same_ordinal_on_disk_and_in_memory() {
    let directory = tempfile::tempdir().expect("tempdir");
    let expected = reference().await;
    let in_memory = assert_ordinals(&expected).await;
    let disk = governed(directory.path().join("disk.run"), ResidencyLimit::DISK).await;
    assert!(disk.disk_path().is_some());
    assert_eq!(disk.entry_count(), expected.entry_count());
    assert_eq!(assert_ordinals(&disk).await, in_memory);
}
