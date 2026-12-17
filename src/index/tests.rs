use futures_util::{FutureExt, StreamExt};
use rdf_structural_model::{BlankNodeId, GraphName, Quad, Subject, Term, Triple};

use super::{
    GraphScope, IndexEdge, IndexEntry, MemoryQuadIndex, MemoryQuadIndexWriter, PhaseRank,
    QuadIndex, QuadIndexWriter, ServedEntry,
};
use crate::encode::{OWL, RDF, RDFS, iri};

fn named(local: &str) -> Subject {
    Subject::Iri(iri("http://example.org/", local))
}

fn blank(label: &str) -> Subject {
    Subject::BlankNode(
        BlankNodeId::try_new(iri("urn:scope:", "a"), label.to_owned()).expect("label"),
    )
}

fn object(subject: &Subject) -> Term {
    match subject {
        Subject::Iri(value) => Term::Iri(value.clone()),
        Subject::BlankNode(value) => Term::BlankNode(value.clone()),
        Subject::Extension(never) => match *never {},
    }
}

fn fixture() -> Vec<Triple> {
    let (a, b, r, d) = (named("A"), named("B"), blank("r"), blank("d"));
    vec![
        Triple::new(a.clone(), iri(RDFS, "subClassOf"), object(&r)),
        Triple::new(r.clone(), iri(OWL, "onProperty"), object(&named("p"))),
        Triple::new(
            r.clone(),
            iri(RDF, "type"),
            Term::Iri(iri(OWL, "Restriction")),
        ),
        Triple::new(d.clone(), iri(OWL, "annotatedSource"), object(&a)),
        Triple::new(a.clone(), iri(RDF, "type"), Term::Iri(iri(OWL, "Class"))),
        Triple::new(b.clone(), iri(RDF, "type"), Term::Iri(iri(OWL, "Class"))),
        Triple::new(a, iri(RDF, "type"), Term::Iri(iri(OWL, "Class"))),
    ]
}

fn ready<T>(future: impl std::future::Future<Output = T>) -> T {
    future.now_or_never().expect("memory index never waits")
}

fn build(quads: impl IntoIterator<Item = Quad>, scope: GraphScope) -> MemoryQuadIndex {
    let mut writer = MemoryQuadIndexWriter::new(scope);
    for quad in quads {
        ready(writer.insert(quad)).expect("insert");
    }
    ready(writer.seal()).expect("seal")
}

fn default_graph(triples: Vec<Triple>) -> impl Iterator<Item = Quad> {
    triples
        .into_iter()
        .map(|triple| Quad::new(triple, GraphName::Default))
}

fn collect<'a, S, E>(stream: S) -> Vec<IndexEntry>
where
    S: futures_core::Stream<Item = Result<ServedEntry<'a>, E>> + Unpin,
    E: std::fmt::Debug,
{
    ready(
        stream
            .map(|entry| entry.expect("entry").to_entry())
            .collect(),
    )
}

#[test]
fn roots_are_independent_of_insertion_order_and_deduplicated() {
    let forward = build(default_graph(fixture()), GraphScope::PerGraph);
    let mut reversed = fixture();
    reversed.reverse();
    let backward = build(default_graph(reversed), GraphScope::PerGraph);
    let one = collect(ready(forward.roots(&GraphName::Default)).expect("roots"));
    let two = collect(ready(backward.roots(&GraphName::Default)).expect("roots"));
    assert_eq!(one, two);
    // Six distinct triples plus one backlink.
    assert_eq!(one.len(), 7);
}

#[test]
fn typing_of_named_subjects_precedes_every_body_entry() {
    let index = build(default_graph(fixture()), GraphScope::PerGraph);
    let ranks: Vec<PhaseRank> = collect(ready(index.roots(&GraphName::Default)).expect("roots"))
        .iter()
        .map(IndexEntry::rank)
        .collect();
    assert_eq!(&ranks[..2], &[PhaseRank::Typing; 2]);
    assert!(ranks[2..].iter().all(|rank| *rank == PhaseRank::Body));
}

#[test]
fn group_spans_ranks_and_carries_reification_backlinks() {
    let index = build(default_graph(fixture()), GraphScope::PerGraph);
    let group = collect(ready(index.group(&GraphName::Default, &named("A"))).expect("group"));
    assert_eq!(group.len(), 3);
    assert_eq!(group[0].rank(), PhaseRank::Typing);
    assert!(group.contains(&IndexEntry::from_parts(
        GraphName::Default,
        PhaseRank::Body,
        named("A"),
        IndexEdge::AnnotatedBy(blank("d")),
    )));
    let backlink = group.last().expect("backlink");
    assert_eq!(
        backlink.triple(),
        Triple::new(blank("d"), iri(OWL, "annotatedSource"), object(&named("A")))
    );
    assert!(backlink.clone().into_graph_triple().is_none());
}

#[test]
fn blank_group_lists_type_edges_first() {
    let index = build(default_graph(fixture()), GraphScope::PerGraph);
    let group = collect(ready(index.group(&GraphName::Default, &blank("r"))).expect("group"));
    assert_eq!(group.len(), 2);
    assert_eq!(group[0].triple().predicate(), &iri(RDF, "type"));
    let absent = collect(ready(index.group(&GraphName::Default, &named("Z"))).expect("group"));
    assert!(absent.is_empty());
}

#[test]
fn named_graphs_are_scoped_apart_unless_merged() {
    let graph = GraphName::Iri(iri("http://example.org/", "g"));
    let quads = || {
        fixture()
            .into_iter()
            .enumerate()
            .map(|(at, triple)| {
                let name = if at % 2 == 0 {
                    graph.clone()
                } else {
                    GraphName::Default
                };
                Quad::new(triple, name)
            })
            .collect::<Vec<_>>()
    };
    let apart = build(quads(), GraphScope::PerGraph);
    let names: Vec<GraphName> = ready(
        ready(apart.graphs())
            .expect("graphs")
            .map(|name| name.expect("name"))
            .collect(),
    );
    assert_eq!(names.len(), 2);
    assert!(names.contains(&graph));
    let scoped = collect(ready(apart.group(&graph, &named("A"))).expect("group"));
    assert!(scoped.iter().all(|entry| entry.graph() == &graph));
    let merged = build(quads(), GraphScope::Union);
    let names: Vec<GraphName> = ready(
        ready(merged.graphs())
            .expect("graphs")
            .map(|name| name.expect("name"))
            .collect(),
    );
    assert_eq!(names, vec![GraphName::Default]);
    let all = collect(ready(merged.roots(&GraphName::Default)).expect("roots"));
    assert_eq!(all.len(), 7);
}
