//! Whole-graph reverse mapping (Mapping §3) through the quad index.
//!
//! The W3C OWL 2 Primer, section 13 (functional syntax), is mapped forward
//! axiom by axiom; the triples are then shuffled with every declaration
//! moved after its first use, indexed, and mapped back. The result must
//! equal the reverse mapping of the same triples in their original order
//! through a plain scanning graph, and contain every forward-mapped axiom.
mod support;

use std::num::NonZeroUsize;
use std::sync::Arc;

use owl_functional_codec::{Event, FunctionalReader, Limits as SyntaxLimits};
use owl_rdf_mapping::index::{
    GovernedQuadIndexWriter, GraphDocumentReader, GraphScope, IndexedGraph, MemoryQuadIndexWriter,
    QuadIndex, QuadIndexWriter, ResidencyLimit, RunDestination,
};
use owl_rdf_mapping::vocabulary::VocabularyTable;
use owl_rdf_mapping::{
    CancellationToken, CoveringDeclarations, DocumentDeclarations, DocumentItem, DocumentReader,
    Limits, WithoutLeftoverDetection, emit_axiom,
};
use owl_structural_model::{Axiom, Entity, EntityKind};
use rdf_structural_model::{GraphName, Quad, Term, Triple};
use sort_governor::{MemoryPressure, SortSpec, SorterConfig, SorterHandle, StaticPressure};
use support::{CollectingSink, Graph, OWL, RDF, RDFS, iri};

const PRIMER: &str = include_str!("fixtures/primer-section-13.ofn");

/// The primer without the reserved `xsd:`/`owl:` prefix declarations, which
/// the functional reader refuses.
fn primer() -> String {
    PRIMER
        .lines()
        .filter(|line| !line.contains("Prefix(xsd:") && !line.contains("Prefix(owl:"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Properties the primer uses without declaring them; OWL 2 DL requires
/// their declarations for an unambiguous reverse mapping.
const UNDECLARED: [(EntityKind, &str); 5] = [
    (
        EntityKind::ObjectProperty,
        "http://example.com/owl/families/hasFather",
    ),
    (
        EntityKind::ObjectProperty,
        "http://example.com/owl/families/hasRelative",
    ),
    (
        EntityKind::ObjectProperty,
        "http://example.com/owl/families/parentOf",
    ),
    (
        EntityKind::ObjectProperty,
        "http://example.org/otherOntologies/families/child",
    ),
    (
        EntityKind::DataProperty,
        "http://example.org/otherOntologies/families/age",
    ),
];

async fn primer_axioms() -> Vec<Axiom> {
    let source = primer();
    let limits = SyntaxLimits {
        token_bytes: NonZeroUsize::new(4096).expect("nonzero"),
        prefixes: 2,
    };
    let mut reader = FunctionalReader::new(source.as_bytes(), limits);
    let mut axioms = Vec::new();
    while let Some(event) = reader.next_event().await.expect("primer parses") {
        if let Event::Axiom(axiom) = event {
            axioms.push(*axiom);
        }
    }
    axioms.extend(
        UNDECLARED.map(|(kind, property)| Axiom::declaration(Entity::new(kind, iri(property)))),
    );
    axioms
}

/// Forward-map every supported primer axiom, each in its own blank scope.
async fn forward(axioms: &[Axiom]) -> (Vec<Axiom>, Vec<Triple>) {
    let (mut supported, mut triples) = (Vec::new(), Vec::new());
    for (at, axiom) in axioms.iter().enumerate() {
        let mut sink = CollectingSink::default();
        let scope = iri(&format!("urn:primer:axiom:{at}"));
        let limits = Limits::default();
        let result = emit_axiom(
            axiom,
            scope,
            &limits,
            &CancellationToken::default(),
            &mut sink,
        )
        .await;
        if result.is_ok() {
            supported.push(axiom.clone());
            triples.extend(sink.0);
        }
    }
    // Mapping §3.1.2: a document has exactly one ontology header.
    triples.push(Triple::new(
        rdf_structural_model::Subject::Iri(iri("urn:primer")),
        support::vocab(RDF, "type"),
        Term::Iri(support::vocab(OWL, "Ontology")),
    ));
    (supported, triples)
}

fn is_declaration(triple: &Triple) -> bool {
    let declaration = [
        "Class",
        "ObjectProperty",
        "DatatypeProperty",
        "AnnotationProperty",
        "NamedIndividual",
    ]
    .iter()
    .map(|local| Term::Iri(support::vocab(OWL, local)))
    .chain([Term::Iri(support::vocab(RDFS, "Datatype"))])
    .any(|kind| triple.object() == &kind);
    triple.predicate() == &support::vocab(RDF, "type") && declaration
}

/// A deterministic shuffle with every declaration after all other triples.
fn shuffled(triples: &[Triple]) -> Vec<Quad> {
    let len = triples.len();
    let mut order: Vec<Triple> = (0..len)
        .map(|at| triples[(at * 7919 + 13) % len].clone())
        .collect();
    order.sort_by_key(is_declaration);
    order
        .into_iter()
        .map(|triple| Quad::new(triple, GraphName::Default))
        .collect()
}

/// Decoded items as sorted debug renderings, and the number of refusals.
type Normalized = (Vec<String>, usize);

fn normalize(outcomes: Vec<Result<DocumentItem, String>>) -> Normalized {
    let refused = outcomes.iter().filter(|outcome| outcome.is_err()).count();
    let mut items: Vec<String> = outcomes
        .into_iter()
        .flatten()
        .map(|item| format!("{item:?}"))
        .collect();
    items.sort();
    (items, refused)
}

async fn oracle(triples: Vec<Triple>) -> Normalized {
    let graph = Graph::new(triples);
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let graph = WithoutLeftoverDetection::new(graph);
    let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
    let mut outcomes = Vec::new();
    while let Some(entry) = reader.next().await.expect("scan") {
        let (root, outcome) = entry.into_parts();
        assert!(outcome.is_ok(), "{root:?} refused: {outcome:?}");
        outcomes.push(outcome.map_err(|error| error.to_string()));
    }
    normalize(outcomes)
}

async fn indexed<I: QuadIndex>(index: &I) -> Normalized
where
    I::Error: std::fmt::Debug,
{
    let graph = IndexedGraph::new(index, GraphName::Default);
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let mut reader =
        GraphDocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
    let mut outcomes = Vec::new();
    while let Some(entry) = reader.next().await.expect("indexed read") {
        assert_eq!(entry.graph(), &GraphName::Default);
        outcomes.push(
            entry
                .into_parts()
                .1
                .into_parts()
                .1
                .map_err(|error| error.to_string()),
        );
    }
    normalize(outcomes)
}

fn sorter() -> SorterHandle {
    let pressure: Arc<dyn MemoryPressure> = Arc::new(StaticPressure::new(1 << 30, 0));
    SorterHandle::spawn(
        SorterConfig::from_fd_limit(256),
        160,
        pressure,
        std::env::temp_dir(),
    )
}

#[tokio::test]
async fn shuffled_primer_maps_back_through_every_index_like_the_scanning_graph() {
    let axioms = primer_axioms().await;
    let (supported, triples) = forward(&axioms).await;
    assert!(
        supported.len() * 4 >= axioms.len() * 3,
        "{} of {} primer axioms map forward",
        supported.len(),
        axioms.len()
    );
    let expected = oracle(triples.clone()).await;
    for axiom in &supported {
        let rendered = format!("{:?}", DocumentItem::Axiom(Box::new(axiom.clone())));
        assert!(expected.0.contains(&rendered), "round trip lost {axiom:?}");
    }

    let mut memory = MemoryQuadIndexWriter::new(GraphScope::PerGraph);
    for quad in shuffled(&triples) {
        memory.insert(quad).await.expect("insert");
    }
    assert_eq!(indexed(&memory.seal().await.expect("seal")).await, expected);

    let directory = tempfile::tempdir().expect("tempdir");
    for (name, residency) in [
        ("disk.run", ResidencyLimit::DISK),
        ("resident.run", ResidencyLimit::default()),
    ] {
        let mut writer = GovernedQuadIndexWriter::new(
            &sorter(),
            SortSpec::new(triples.len() as u64, 0),
            GraphScope::PerGraph,
            RunDestination::new(directory.path().join(name), residency),
        )
        .await
        .expect("admitted");
        for quad in shuffled(&triples) {
            writer.insert(quad).await.expect("insert");
        }
        let index = writer.seal().await.expect("seal");
        assert_eq!(indexed(&index).await, expected, "{name}");
    }
}

/// A vocabulary table collected from the document itself, vouched for as
/// covering it, types every root as the graph's own declarations do.
#[tokio::test]
async fn covering_vocabulary_table_maps_like_the_graph_declarations() {
    let axioms = primer_axioms().await;
    let (_, triples) = forward(&axioms).await;
    let expected = oracle(triples.clone()).await;
    let mut table = VocabularyTable::new();
    triples.iter().for_each(|triple| table.observe(triple));
    let covering = CoveringDeclarations::new(&table);
    let graph = Graph::new(triples);
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let graph = WithoutLeftoverDetection::new(graph);
    let mut reader = DocumentReader::new(&graph, &covering, &limits, &cancellation);
    let mut outcomes = Vec::new();
    while let Some(entry) = reader.next().await.expect("scan") {
        outcomes.push(entry.into_parts().1.map_err(|error| error.to_string()));
    }
    assert_eq!(normalize(outcomes), expected);
}
