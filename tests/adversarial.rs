//! Independent acceptance oracles for the bounded W3C mapping slice.
mod support;
use iri_rfc3987::Iri;
use owl_rdf_mapping::{
    CancellationToken, Limits, MappingError, OwnedPattern, Pattern, RdfRead, ReadError, Row,
    TripleCursor, read_axiom,
};
use owl_structural_model::{
    Axiom, ClassExpression, ObjectPropertyChain, ObjectPropertyExpression,
    SubObjectPropertyExpression,
};
use rdf_structural_model::{BlankNodeId, Subject, Term, Triple};
use std::future::Future;
use std::task::{Context, Poll, Waker};
use support::map_axiom;
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const OWL: &str = "http://www.w3.org/2002/07/owl#";
const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
fn iri(s: &str) -> Iri<String> {
    Iri::parse_owned(s.to_owned()).unwrap()
}
fn vocabulary(ns: &str, name: &str) -> Iri<String> {
    iri(&format!("{ns}{name}"))
}
fn named(s: &str) -> Subject {
    Subject::Iri(iri(s))
}
fn node(label: &str) -> Subject {
    Subject::BlankNode(BlankNodeId::try_new(iri("urn:external-fixture"), label.to_owned()).unwrap())
}
fn term(s: &Subject) -> Term {
    match s {
        Subject::Iri(v) => Term::Iri(v.clone()),
        Subject::BlankNode(v) => Term::BlankNode(v.clone()),
        Subject::Extension(v) => match *v {},
    }
}
fn triple(s: Subject, ns: &str, p: &str, o: Term) -> Triple {
    Triple::new(s, vocabulary(ns, p), o)
}
fn typed(name: &str, ns: &str, kind: &str) -> Triple {
    triple(named(name), RDF, "type", Term::Iri(vocabulary(ns, kind)))
}
// The fixture backend is immediately ready. A pending future is a test defect,
// not something this helper hides with a spin loop or background executor.
fn ready<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    match std::pin::pin!(future).as_mut().poll(&mut context) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("in-memory acceptance fixture unexpectedly pending"),
    }
}
struct Graph(Vec<Triple>);
struct Cursor<'a> {
    graph: &'a [Triple],
    pattern: OwnedPattern,
    offset: usize,
}
impl<'a> TripleCursor<'a> for Cursor<'a> {
    type Error = std::convert::Infallible;
    async fn next(&mut self) -> Result<Option<Row<'a>>, Self::Error> {
        while let Some(row) = self.graph.get(self.offset) {
            self.offset += 1;
            if self.pattern.matches(row) {
                return Ok(Some(Row::of(row)));
            }
        }
        Ok(None)
    }
}
impl RdfRead for Graph {
    type Error = std::convert::Infallible;
    type Cursor<'a> = Cursor<'a>;
    async fn query(
        &self,
        pattern: Pattern<'_>,
        _max_term_bytes: usize,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        Ok(Cursor {
            graph: &self.0,
            pattern: pattern.owned(),
            offset: 0,
        })
    }
}
fn existential() -> Axiom {
    Axiom::sub_class_of(
        ClassExpression::named(iri("urn:A")),
        ClassExpression::object_some_values_from(
            ObjectPropertyExpression::named(iri("urn:p")),
            ClassExpression::named(iri("urn:B")),
        ),
    )
}
fn expression_graph() -> (Triple, Graph) {
    let restriction = node("restriction");
    let root = triple(named("urn:A"), RDFS, "subClassOf", term(&restriction));
    let rows = vec![
        root.clone(),
        triple(
            restriction.clone(),
            RDF,
            "type",
            Term::Iri(vocabulary(OWL, "Restriction")),
        ),
        triple(
            restriction.clone(),
            OWL,
            "onProperty",
            Term::Iri(iri("urn:p")),
        ),
        triple(restriction, OWL, "someValuesFrom", Term::Iri(iri("urn:B"))),
        typed("urn:p", OWL, "ObjectProperty"),
        typed("urn:A", OWL, "Class"),
        typed("urn:B", OWL, "Class"),
    ];
    (root, Graph(rows))
}
#[test]
fn existential_matches_independent_w3c_triples_with_fresh_scope() {
    let limits = Limits::default();
    let cancel = CancellationToken::default();
    let first = map_axiom(&existential(), iri("urn:first-call"), &limits, &cancel).unwrap();
    let second = map_axiom(&existential(), iri("urn:second-call"), &limits, &cancel).unwrap();
    let Term::BlankNode(first_node) = first.root.object() else {
        panic!("restriction must be blank")
    };
    let Term::BlankNode(second_node) = second.root.object() else {
        panic!("restriction must be blank")
    };
    assert_ne!(first_node, second_node);
    let restriction = Subject::BlankNode(first_node.clone());
    let expected = [
        triple(named("urn:A"), RDFS, "subClassOf", term(&restriction)),
        triple(
            restriction.clone(),
            RDF,
            "type",
            Term::Iri(vocabulary(OWL, "Restriction")),
        ),
        triple(
            restriction.clone(),
            OWL,
            "onProperty",
            Term::Iri(iri("urn:p")),
        ),
        triple(restriction, OWL, "someValuesFrom", Term::Iri(iri("urn:B"))),
    ];
    assert_eq!(first.triples.len(), expected.len());
    for row in &expected {
        assert!(
            first.triples.contains(row),
            "missing oracle triple: {row:?}"
        );
    }
    // Apply ONE consistent bijection to every occurrence, rather than treating
    // individual blank-node positions as independent wildcard matches.
    let renamed: Vec<_> = first
        .triples
        .iter()
        .map(|row| {
            let subject = match row.subject() {
                Subject::BlankNode(v) if v == first_node => Subject::BlankNode(second_node.clone()),
                other => other.clone(),
            };
            let object = match row.object() {
                Term::BlankNode(v) if v == first_node => Term::BlankNode(second_node.clone()),
                other => other.clone(),
            };
            Triple::new(subject, row.predicate().clone(), object)
        })
        .collect();
    assert_eq!(renamed.len(), second.triples.len());
    for row in renamed {
        assert!(second.triples.contains(&row));
    }
}
#[test]
fn reverse_does_not_conflate_annotation_and_object_property() {
    let (root, mut graph) = expression_graph();
    graph.0.push(typed("urn:p", OWL, "AnnotationProperty"));
    assert!(matches!(
        ready(read_axiom(
            &root,
            &graph,
            &owl_rdf_mapping::DocumentDeclarations,
            &Limits::default(),
            &CancellationToken::default()
        )),
        Err(ReadError::Mapping(MappingError::PropertyTyping { .. }))
    ));
}
#[test]
fn reverse_does_not_conflate_class_and_datatype_filler() {
    let (root, mut graph) = expression_graph();
    graph.0.push(typed("urn:B", RDFS, "Datatype"));
    assert!(matches!(
        ready(read_axiom(
            &root,
            &graph,
            &owl_rdf_mapping::DocumentDeclarations,
            &Limits::default(),
            &CancellationToken::default()
        )),
        Err(ReadError::Mapping(MappingError::Malformed(
            "datatype used as class expression"
        )))
    ));
}
fn chain_graph() -> (Triple, Graph, Subject) {
    let cell = node("cell");
    let root = triple(named("urn:super"), OWL, "propertyChainAxiom", term(&cell));
    let rows = vec![
        root.clone(),
        triple(cell.clone(), RDF, "first", Term::Iri(iri("urn:p"))),
        triple(cell.clone(), RDF, "rest", term(&cell)),
        typed("urn:super", OWL, "ObjectProperty"),
        typed("urn:p", OWL, "ObjectProperty"),
    ];
    (root, Graph(rows), cell)
}
#[test]
fn cyclic_chain_and_distinct_rest_alternatives_are_rejected() {
    let (root, mut graph, cell) = chain_graph();
    assert!(matches!(
        ready(read_axiom(
            &root,
            &graph,
            &owl_rdf_mapping::DocumentDeclarations,
            &Limits::default(),
            &CancellationToken::default()
        )),
        Err(ReadError::Mapping(MappingError::Cycle))
    ));
    graph
        .0
        .push(triple(cell, RDF, "rest", Term::Iri(vocabulary(RDF, "nil"))));
    assert!(matches!(
        ready(read_axiom(&root, &graph, &owl_rdf_mapping::DocumentDeclarations,
            &Limits::default(),
            &CancellationToken::default()
        )),
        Err(ReadError::Mapping(MappingError::Ambiguous(predicate)))
            if predicate == "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest"
    ));
}
#[test]
fn unrelated_annotation_descriptor_does_not_poison_subclass() {
    let root = triple(named("urn:A"), RDFS, "subClassOf", Term::Iri(iri("urn:B")));
    let descriptor = node("unrelated");
    let graph = Graph(vec![
        root.clone(),
        typed("urn:A", OWL, "Class"),
        typed("urn:B", OWL, "Class"),
        triple(
            named("urn:A"),
            "urn:",
            "note",
            Term::Iri(iri("urn:note-value")),
        ),
        typed("urn:note", OWL, "AnnotationProperty"),
        typed("urn:author", OWL, "AnnotationProperty"),
        triple(
            descriptor.clone(),
            RDF,
            "type",
            Term::Iri(vocabulary(OWL, "Annotation")),
        ),
        triple(
            descriptor.clone(),
            OWL,
            "annotatedSource",
            Term::Iri(iri("urn:A")),
        ),
        triple(
            descriptor.clone(),
            OWL,
            "annotatedProperty",
            Term::Iri(iri("urn:note")),
        ),
        triple(
            descriptor.clone(),
            OWL,
            "annotatedTarget",
            Term::Iri(iri("urn:note-value")),
        ),
        triple(descriptor, "urn:", "author", Term::Iri(iri("urn:writer"))),
    ]);
    let result = ready(read_axiom(
        &root,
        &graph,
        &owl_rdf_mapping::DocumentDeclarations,
        &Limits::default(),
        &CancellationToken::default(),
    ))
    .unwrap();
    assert_eq!(
        result,
        Axiom::sub_class_of(
            ClassExpression::named(iri("urn:A")),
            ClassExpression::named(iri("urn:B"))
        )
    );
}

#[test]
fn property_chain_oracle_preserves_direction_order_and_repeated_members() {
    let chain = ObjectPropertyChain::try_new(vec![
        ObjectPropertyExpression::named(iri("urn:p")),
        ObjectPropertyExpression::named(iri("urn:q")),
        ObjectPropertyExpression::named(iri("urn:p")),
    ])
    .unwrap();
    let axiom: Axiom = Axiom::sub_object_property_of(
        SubObjectPropertyExpression::Chain(chain),
        ObjectPropertyExpression::named(iri("urn:super")),
    );
    let result = map_axiom(
        &axiom,
        iri("urn:chain-scope"),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    assert_eq!(result.root.subject(), &named("urn:super"));
    assert_eq!(
        result.root.predicate(),
        &vocabulary(OWL, "propertyChainAxiom")
    );
    assert_eq!(result.triples.len(), 7);
    let mut tail = result.root.object().clone();
    for expected in ["urn:p", "urn:q", "urn:p"] {
        let subject = match &tail {
            Term::BlankNode(v) => Subject::BlankNode(v.clone()),
            _ => panic!("nonblank list cell"),
        };
        let first: Vec<_> = result
            .triples
            .iter()
            .filter(|t| t.subject() == &subject && t.predicate() == &vocabulary(RDF, "first"))
            .collect();
        let rest: Vec<_> = result
            .triples
            .iter()
            .filter(|t| t.subject() == &subject && t.predicate() == &vocabulary(RDF, "rest"))
            .collect();
        assert_eq!(first.len(), 1);
        assert_eq!(rest.len(), 1);
        assert_eq!(first[0].object(), &Term::Iri(iri(expected)));
        tail = rest[0].object().clone();
    }
    assert_eq!(tail, Term::Iri(vocabulary(RDF, "nil")));
}
