//! Axioms that contain a node many times, and long lists.
use owl_rdf_mapping::{
    CancellationToken, DocumentDeclarations, DocumentItem, LimitReached, Limits, MappingError,
    index::{GraphDocumentReader, IndexedGraph},
    read_axiom,
};
use owl_structural_model::{Axiom, ClassExpression, MemoryBudget};
use rdf_structural_model::{BlankNodeId, GraphName, Subject, Term, Triple};

use crate::support::{Graph, OWL, RDF, RDFS, iri, run, triple, vocab};
use crate::{below, indexed, mapping, named, written};

fn node(name: &str) -> BlankNodeId {
    BlankNodeId::try_new(iri("urn:document"), name.to_owned()).unwrap()
}

/// `roots` classes below one expression in which every level has the next one
/// twice.
fn doubling(levels: usize, roots: usize) -> Vec<Triple> {
    let of = |name: String| Subject::BlankNode(node(&name));
    let to = |name: String| Term::BlankNode(node(&name));
    let class = || Term::Iri(vocab(OWL, "Class"));
    let ontology = Subject::Iri(iri("urn:o"));
    let mut rows = vec![triple(
        ontology,
        RDF,
        "type",
        Term::Iri(vocab(OWL, "Ontology")),
    )];
    for root in 0..roots {
        let root = Subject::Iri(iri(&format!("urn:A{root}")));
        rows.push(triple(root.clone(), RDF, "type", class()));
        rows.push(triple(root, RDFS, "subClassOf", to("x0".into())));
    }
    for level in 0..levels {
        let next = || match level + 1 {
            last if last == levels => Term::Iri(iri("urn:A0")),
            next => to(format!("x{next}")),
        };
        let (x, not) = (of(format!("x{level}")), format!("not{level}"));
        let (first, second) = (format!("first{level}"), format!("second{level}"));
        rows.extend([
            triple(x.clone(), RDF, "type", class()),
            triple(x, OWL, "intersectionOf", to(first.clone())),
            triple(of(first.clone()), RDF, "first", to(not.clone())),
            triple(of(first), RDF, "rest", to(second.clone())),
            triple(of(second.clone()), RDF, "first", next()),
            triple(of(second), RDF, "rest", Term::Iri(vocab(RDF, "nil"))),
            triple(of(not.clone()), RDF, "type", class()),
            triple(of(not), OWL, "complementOf", next()),
        ]);
    }
    rows
}

/// Every `SubClassOf` of the document, or why it was refused.
fn sub_classes(rows: Vec<Triple>) -> Vec<Result<Axiom, MappingError>> {
    let index = indexed(rows);
    let graph = IndexedGraph::new(&index, GraphName::Default);
    let (limits, token) = (Limits::default(), CancellationToken::default());
    let mut reader = GraphDocumentReader::new(&graph, &DocumentDeclarations, &limits, &token);
    let mut found = Vec::new();
    while let Some(entry) = run(reader.next()).unwrap() {
        let (root, outcome) = entry.into_parts().1.into_parts();
        if root.predicate() == &vocab(RDFS, "subClassOf") {
            found.push(outcome.map(|item| match item {
                DocumentItem::Axiom(axiom) => *axiom,
                other => panic!("not an axiom: {other:?}"),
            }));
        }
    }
    found
}

#[test]
fn an_expression_may_be_shared_but_not_without_end() {
    // 8 levels: about 500 nodes are repeated, and the axiom has them all.
    let shared = sub_classes(doubling(8, 1)).remove(0).unwrap();
    let distinct = Graph::new(written(&shared).1).rows.len();
    assert!(
        distinct > 1_900,
        "{distinct} triples when nothing is shared"
    );

    // 30 levels would give a billion expressions, from 243 triples.
    for refused in sub_classes(doubling(30, 100)) {
        let limit = refused.unwrap_err();
        assert_eq!(limit, MappingError::Limit(LimitReached::RepeatedNodes));
        assert!(limit.to_string().contains("1024 times"), "{limit}");
    }
}

#[test]
fn a_list_of_tens_of_thousands_is_read_and_a_circular_one_is_named_so() {
    let names = (0..30_000).map(|it| named(&format!("urn:C{it}"))).collect();
    let axiom = below(ClassExpression::object_union_of(names).unwrap());
    let (root, mut rows) = written(&axiom);
    let token = CancellationToken::default();
    let read = |rows: Vec<Triple>| {
        let index = indexed(rows);
        let graph = IndexedGraph::new(&index, GraphName::Default);
        run(read_axiom(
            &root,
            &graph,
            &DocumentDeclarations,
            &Limits::default(),
            &token,
        ))
        .map_err(mapping)
    };
    assert!(read(rows.clone()).unwrap() == axiom);

    // The last cell goes on with the first.
    let list = |row: &&Triple| row.predicate() == &vocab(OWL, "unionOf");
    let first = rows.iter().find(list).unwrap().object().clone();
    let nil = Term::Iri(vocab(RDF, "nil"));
    let last = rows.iter_mut().find(|row| row.object() == &nil).unwrap();
    *last = Triple::new(last.subject().clone(), last.predicate().clone(), first);
    assert_eq!(read(rows).unwrap_err(), MappingError::Cycle);
}

#[test]
fn a_budget_gives_the_bytes_and_leaves_the_depth() {
    let limits = Limits::within(MemoryBudget::mebibytes(8));
    assert_eq!(limits.axiom_bytes.get(), 8 << 20);
    assert_eq!(limits.depth, Limits::default().depth);
}
