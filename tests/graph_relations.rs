//! Property and individual relations (Mapping §3.2.5, Tables 16 and 17)
//! reverse-mapped from whole graphs through the quad index, with triples in
//! scrambled order and every declaration after its first use.
mod support;

use owl_rdf_mapping::index::{
    GraphDocumentReader, GraphScope, IndexedGraph, MemoryQuadIndexWriter, QuadIndexWriter,
};
use owl_rdf_mapping::{CancellationToken, DocumentDeclarations, DocumentItem, Limits};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, Individual, ObjectPropertyExpression,
};
use rdf_structural_model::{BlankNodeId, GraphName, Literal, Quad, Subject, Term, Triple};
use support::{OWL, RDF, RDFS, iri, vocab};

fn named(local: &str) -> Subject {
    Subject::Iri(iri(&format!("http://example.org/{local}")))
}
fn uri(local: &str) -> Term {
    Term::Iri(iri(&format!("http://example.org/{local}")))
}
fn blank(label: &str) -> BlankNodeId {
    BlankNodeId::try_new(iri("urn:relations"), label.to_owned()).unwrap()
}
fn node(label: &str) -> Subject {
    Subject::BlankNode(blank(label))
}
fn t(subject: Subject, ns: &str, local: &str, object: Term) -> Triple {
    Triple::new(subject, vocab(ns, local), object)
}
fn declare(local: &str, kind: &str) -> Triple {
    t(named(local), RDF, "type", Term::Iri(vocab(OWL, kind)))
}
fn list(prefix: &str, members: &[Term]) -> (Term, Vec<Triple>) {
    let mut triples = Vec::new();
    for (at, member) in members.iter().enumerate() {
        let cell = node(&format!("{prefix}{at}"));
        triples.push(t(cell.clone(), RDF, "first", member.clone()));
        let rest = if at + 1 == members.len() {
            Term::Iri(vocab(RDF, "nil"))
        } else {
            Term::BlankNode(blank(&format!("{prefix}{}", at + 1)))
        };
        triples.push(t(cell, RDF, "rest", rest));
    }
    (Term::BlankNode(blank(&format!("{prefix}0"))), triples)
}
fn ex(local: &str) -> iri_rfc3987::Iri<String> {
    iri(&format!("http://example.org/{local}"))
}
fn op(local: &str) -> ObjectPropertyExpression {
    ObjectPropertyExpression::named(ex(local))
}
fn individual(local: &str) -> Individual {
    Individual::named(ex(local))
}
fn comment(text: &str) -> AxiomAnnotations {
    AxiomAnnotations::new(vec![Annotation::new(
        vocab(RDFS, "comment"),
        AnnotationValue::Literal(Literal::string(text)),
    )])
}

/// Scramble deterministically, then move every declaration to the end;
/// decode every non-declaration entry.
async fn outcomes(triples: Vec<Triple>) -> Vec<Result<String, String>> {
    let len = triples.len();
    let mut order: Vec<Triple> = (0..len)
        .map(|at| triples[(at * 31 + 7) % len].clone())
        .collect();
    assert_ne!(len % 31, 0, "the stride must permute the fixture");
    order.sort_by_key(|triple| {
        triple.predicate() == &vocab(RDF, "type") && matches!(triple.subject(), Subject::Iri(_))
    });
    let mut writer = MemoryQuadIndexWriter::new(GraphScope::PerGraph);
    for triple in order {
        writer
            .insert(Quad::new(triple, GraphName::Default))
            .await
            .unwrap();
    }
    let header = t(
        named("ontology"),
        RDF,
        "type",
        Term::Iri(vocab(OWL, "Ontology")),
    );
    writer
        .insert(Quad::new(header, GraphName::Default))
        .await
        .unwrap();
    let index = writer.seal().await.unwrap();
    let graph = IndexedGraph::new(&index, GraphName::Default);
    let (limits, cancellation) = (Limits::default(), CancellationToken::default());
    let mut reader =
        GraphDocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
    let mut items = Vec::new();
    while let Some(entry) = reader.next().await.unwrap() {
        let (root, outcome) = entry.into_parts().1.into_parts();
        match outcome {
            Ok(DocumentItem::Axiom(axiom)) if matches!(*axiom, Axiom::Declaration { .. }) => {}
            Ok(DocumentItem::Ontology(_)) => {}
            Ok(item) => items.push(Ok(format!("{item:?}"))),
            Err(error) => items.push(Err(format!("{root:?}: {error}"))),
        }
    }
    items
}

async fn decode(triples: Vec<Triple>) -> Vec<String> {
    let mut items: Vec<String> = outcomes(triples)
        .await
        .into_iter()
        .map(|item| item.unwrap_or_else(|error| panic!("{error}")))
        .collect();
    items.sort();
    items
}

fn expect(axioms: Vec<Axiom>) -> Vec<String> {
    let mut items: Vec<String> = axioms
        .into_iter()
        .map(|axiom| format!("{:?}", DocumentItem::Axiom(Box::new(axiom))))
        .collect();
    items.sort();
    items
}

fn properties(kind: &str, locals: &[&str]) -> Vec<Triple> {
    locals.iter().map(|local| declare(local, kind)).collect()
}

#[tokio::test]
async fn inverse_equivalent_and_disjoint_properties() {
    let mut triples = properties("ObjectProperty", &["p", "q", "r"]);
    triples.extend(properties("DatatypeProperty", &["d", "e"]));
    triples.extend([
        t(named("p"), OWL, "inverseOf", uri("q")),
        t(named("p"), OWL, "equivalentProperty", uri("r")),
        t(named("d"), OWL, "propertyDisjointWith", uri("e")),
        t(named("d"), OWL, "equivalentProperty", uri("e")),
        t(node("inv"), OWL, "inverseOf", uri("p")),
        t(node("inv"), OWL, "propertyDisjointWith", uri("q")),
    ]);
    assert_eq!(
        decode(triples).await,
        expect(vec![
            Axiom::inverse_object_properties(op("p"), op("q")),
            Axiom::equivalent_object_properties(vec![op("p"), op("r")]).unwrap(),
            Axiom::disjoint_data_properties(vec![ex("d"), ex("e")]).unwrap(),
            Axiom::equivalent_data_properties(vec![ex("d"), ex("e")]).unwrap(),
            Axiom::disjoint_object_properties(vec![
                ObjectPropertyExpression::inverse_of(ex("p")),
                op("q"),
            ])
            .unwrap(),
        ])
    );
}

#[tokio::test]
async fn mixed_property_kinds_are_refused() {
    let mut triples = properties("ObjectProperty", &["p"]);
    triples.extend(properties("DatatypeProperty", &["d"]));
    triples.push(t(named("p"), OWL, "equivalentProperty", uri("d")));
    let outcomes = outcomes(triples).await;
    assert_eq!(outcomes.len(), 1);
    assert!(
        outcomes[0]
            .as_ref()
            .is_err_and(|error| error.contains("mixes"))
    );
}

#[tokio::test]
async fn same_and_different_individuals_with_reified_annotation() {
    let mut triples = vec![
        declare("a", "NamedIndividual"),
        declare("b", "NamedIndividual"),
        t(named("a"), OWL, "sameAs", uri("b")),
        t(named("a"), OWL, "differentFrom", uri("c")),
        t(node("ax"), RDF, "type", Term::Iri(vocab(OWL, "Axiom"))),
        t(node("ax"), OWL, "annotatedSource", uri("a")),
        t(
            node("ax"),
            OWL,
            "annotatedProperty",
            Term::Iri(vocab(OWL, "sameAs")),
        ),
        t(node("ax"), OWL, "annotatedTarget", uri("b")),
        t(
            node("ax"),
            RDFS,
            "comment",
            Term::Literal(Literal::string("merged")),
        ),
    ];
    triples.push(declare("c", "NamedIndividual"));
    assert_eq!(
        decode(triples).await,
        expect(vec![
            Axiom::same_individual(vec![individual("a"), individual("b")])
                .unwrap()
                .with_annotations(comment("merged")),
            Axiom::different_individuals(vec![individual("a"), individual("c")]).unwrap(),
        ])
    );
}

#[tokio::test]
async fn nary_all_different_and_all_disjoint_properties() {
    let (people, mut triples) = list("l", &[uri("a"), uri("b"), uri("c")]);
    let (roles, role_cells) = list("m", &[uri("p"), uri("q"), uri("r")]);
    triples.extend(role_cells);
    triples.extend([
        t(
            node("all"),
            RDF,
            "type",
            Term::Iri(vocab(OWL, "AllDifferent")),
        ),
        t(node("all"), OWL, "distinctMembers", people),
        t(
            node("roles"),
            RDF,
            "type",
            Term::Iri(vocab(OWL, "AllDisjointProperties")),
        ),
        t(node("roles"), OWL, "members", roles),
        t(
            node("roles"),
            RDFS,
            "comment",
            Term::Literal(Literal::string("roles")),
        ),
    ]);
    triples.extend(properties("ObjectProperty", &["p", "q", "r"]));
    triples.extend(properties("NamedIndividual", &["a", "b", "c"]));
    assert_eq!(
        decode(triples).await,
        expect(vec![
            Axiom::different_individuals(vec![individual("a"), individual("b"), individual("c")])
                .unwrap(),
            Axiom::disjoint_object_properties(vec![op("p"), op("q"), op("r")])
                .unwrap()
                .with_annotations(comment("roles")),
        ])
    );
}
