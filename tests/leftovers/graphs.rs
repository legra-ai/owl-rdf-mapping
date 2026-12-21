//! Small document graphs with structure that no item reaches.
use rdf_structural_model::{BlankNodeId, Literal, Subject, Term, Triple};

use crate::support::{OWL, RDF, RDFS, declaration, iri, triple, vocab};

const XSD_NON_NEGATIVE: &str = "http://www.w3.org/2001/XMLSchema#nonNegativeInteger";

pub fn blank(label: &str) -> Subject {
    Subject::BlankNode(BlankNodeId::try_new(iri("urn:test:scope"), label.to_owned()).unwrap())
}

fn blank_term(label: &str) -> Term {
    crate::support::term(&blank(label))
}

pub fn named(local: &str) -> Term {
    Term::Iri(iri(&format!("http://example.org/{local}")))
}

fn subject(local: &str) -> Subject {
    Subject::Iri(iri(&format!("http://example.org/{local}")))
}

fn owl(local: &str) -> Term {
    Term::Iri(vocab(OWL, local))
}

fn one() -> Term {
    Term::Literal(Literal::typed("1", iri(XSD_NON_NEGATIVE)).unwrap())
}

/// An ontology header, a class `A` and `B`, and an object property `p`.
pub fn header() -> Vec<Triple> {
    vec![
        triple(subject("onto"), RDF, "type", owl("Ontology")),
        declaration("http://example.org/A", "Class"),
        declaration("http://example.org/B", "Class"),
        declaration("http://example.org/p", "ObjectProperty"),
    ]
}

/// A restriction without its `owl:onProperty`: no pattern of Mapping
/// Table 13 matches it.
pub fn restriction_fragment(label: &str) -> Vec<Triple> {
    vec![
        triple(blank(label), RDF, "type", owl("Restriction")),
        triple(blank(label), OWL, "minCardinality", one()),
    ]
}

/// A list cell nothing refers to.
pub fn orphan_list_cell(label: &str) -> Vec<Triple> {
    vec![
        triple(blank(label), RDF, "first", named("A")),
        triple(blank(label), RDF, "rest", Term::Iri(vocab(RDF, "nil"))),
    ]
}

/// A reification descriptor whose main triple `source rdfs:subClassOf B`
/// is not in the graph.
pub fn descriptor_without_main_triple(label: &str, source: &str) -> Vec<Triple> {
    vec![
        triple(blank(label), RDF, "type", owl("Axiom")),
        triple(blank(label), OWL, "annotatedSource", named(source)),
        triple(
            blank(label),
            OWL,
            "annotatedProperty",
            Term::Iri(vocab(RDFS, "subClassOf")),
        ),
        triple(blank(label), OWL, "annotatedTarget", named("B")),
        triple(
            blank(label),
            RDFS,
            "label",
            Term::Literal(Literal::string("why")),
        ),
    ]
}

/// Two ontology headers, each with an import and a declaration between.
pub fn two_headers() -> Vec<Triple> {
    let imports = |local: &str| Term::Iri(iri(&format!("http://example.org/imported-{local}")));
    vec![
        triple(subject("second"), RDF, "type", owl("Ontology")),
        triple(subject("second"), OWL, "imports", imports("b")),
        declaration("http://example.org/A", "Class"),
        triple(subject("first"), RDF, "type", owl("Ontology")),
        triple(subject("first"), OWL, "imports", imports("a")),
    ]
}

/// `source rdfs:subClassOf target` with the annotation `rdfs:label "why"`
/// on a descriptor `label`.
pub fn annotated_subclass(label: &str, source: &str, target: &str) -> Vec<Triple> {
    let mut triples = vec![triple(subject(source), RDFS, "subClassOf", named(target))];
    triples.extend(
        descriptor_without_main_triple(label, source)
            .into_iter()
            .map(|row| {
                if row.predicate() == &vocab(OWL, "annotatedTarget") {
                    triple(blank(label), OWL, "annotatedTarget", named(target))
                } else {
                    row
                }
            }),
    );
    triples
}

/// An `owl:Annotation` descriptor `label` of the triple
/// `source property target`, carrying `rdfs:label "nested"`.
pub fn annotation_descriptor(
    label: &str,
    source: Term,
    property: iri_rfc3987::Iri<String>,
    target: Term,
) -> Vec<Triple> {
    vec![
        triple(blank(label), RDF, "type", owl("Annotation")),
        triple(blank(label), OWL, "annotatedSource", source),
        triple(blank(label), OWL, "annotatedProperty", Term::Iri(property)),
        triple(blank(label), OWL, "annotatedTarget", target),
        triple(
            blank(label),
            RDFS,
            "label",
            Term::Literal(Literal::string("nested")),
        ),
    ]
}

/// `label` is the complete restriction `p some filler`.
pub fn some_values_from(label: &str, filler: Term) -> Vec<Triple> {
    vec![
        triple(blank(label), RDF, "type", owl("Restriction")),
        triple(blank(label), OWL, "onProperty", named("p")),
        triple(blank(label), OWL, "someValuesFrom", filler),
    ]
}

/// Two complete restrictions no axiom uses, the outer naming the inner as
/// its filler. Mapping Table 13 translates both; the inner one is consumed
/// by the outer's translation when the outer comes first.
pub fn unused_nested_restrictions() -> Vec<Triple> {
    let mut triples = some_values_from("outer", blank_term("inner"));
    triples.extend(some_values_from("inner", named("A")));
    triples
}

/// The second half of a construct split over two documents: the
/// restriction and its filler list are here, the `rdfs:subClassOf` triple
/// that roots them is in the other document, and the list is cut after
/// its first cell.
pub fn split_construct() -> Vec<Triple> {
    vec![
        triple(blank("union"), RDF, "type", owl("Class")),
        triple(blank("union"), OWL, "unionOf", blank_term("cell")),
        triple(blank("cell"), RDF, "first", named("A")),
        triple(blank("cell"), RDF, "rest", blank_term("missing")),
    ]
}

/// A list that runs into itself, under a class that uses it.
pub fn cyclic_list() -> Vec<Triple> {
    vec![
        triple(subject("A"), OWL, "equivalentClass", blank_term("loop")),
        triple(blank("loop"), RDF, "type", owl("Class")),
        triple(blank("loop"), OWL, "intersectionOf", blank_term("c1")),
        triple(blank("c1"), RDF, "first", named("B")),
        triple(blank("c1"), RDF, "rest", blank_term("c2")),
        triple(blank("c2"), RDF, "first", named("A")),
        triple(blank("c2"), RDF, "rest", blank_term("c1")),
    ]
}

/// Two restrictions that name each other as filler, used by no axiom.
pub fn cyclic_restrictions() -> Vec<Triple> {
    let mut triples = some_values_from("ping", blank_term("pong"));
    triples.extend(some_values_from("pong", blank_term("ping")));
    triples
}

/// One blank restriction used by two axioms, and one orphan beside it.
pub fn shared_blank_node() -> Vec<Triple> {
    let mut triples = some_values_from("shared", named("B"));
    triples.push(triple(
        subject("A"),
        RDFS,
        "subClassOf",
        blank_term("shared"),
    ));
    triples.push(triple(
        subject("B"),
        RDFS,
        "subClassOf",
        blank_term("shared"),
    ));
    triples.extend(restriction_fragment("orphan"));
    triples
}

/// A used restriction with one predicate too many: its root is refused,
/// and the refusal reports its triples.
pub fn refused_root() -> Vec<Triple> {
    let mut triples = some_values_from("extra", named("B"));
    triples.push(triple(blank("extra"), OWL, "minCardinality", one()));
    triples.push(triple(
        subject("A"),
        RDFS,
        "subClassOf",
        blank_term("extra"),
    ));
    triples
}

/// Every hand-made case, named, each on top of [`header`].
pub fn cases() -> Vec<(&'static str, Vec<Triple>)> {
    let on_header = |extra: Vec<Triple>| header().into_iter().chain(extra).collect::<Vec<_>>();
    let mut everything = restriction_fragment("r");
    everything.extend(orphan_list_cell("l"));
    everything.extend(descriptor_without_main_triple("d", "Unstated"));
    everything.extend(unused_nested_restrictions());
    everything.extend(split_construct());
    everything.extend(cyclic_list());
    everything.extend(cyclic_restrictions());
    everything.extend(shared_blank_node());
    everything.extend(refused_root());
    // The same triples with every blank subject's rows scattered, as a
    // store that does not cluster by subject scans them.
    let scattered: Vec<Triple> = {
        let all = on_header(everything.clone());
        let len = all.len();
        (0..len)
            .map(|at| all[(at * 7919 + 13) % len].clone())
            .collect()
    };
    assert_eq!(scattered.len(), on_header(everything.clone()).len());
    vec![
        ("clean", header()),
        ("restriction fragment", on_header(restriction_fragment("r"))),
        ("orphan list cell", on_header(orphan_list_cell("l"))),
        (
            "descriptor without main triple",
            on_header(descriptor_without_main_triple("d", "Unstated")),
        ),
        (
            "descriptor for an absent triple of a mapped subject",
            on_header(descriptor_without_main_triple("d", "A")),
        ),
        (
            "unused nested restrictions",
            on_header(unused_nested_restrictions()),
        ),
        (
            "unused nested restrictions, inner first",
            on_header(unused_nested_restrictions().into_iter().rev().collect()),
        ),
        ("split construct", on_header(split_construct())),
        ("cyclic list", on_header(cyclic_list())),
        ("cyclic restrictions", on_header(cyclic_restrictions())),
        ("shared blank node", on_header(shared_blank_node())),
        ("refused root", on_header(refused_root())),
        ("everything", on_header(everything)),
        ("everything, scattered", scattered),
        ("two headers", two_headers()),
        (
            "annotated axiom beside a descriptor of an absent triple",
            on_header(
                annotated_subclass("kept", "A", "B")
                    .into_iter()
                    .chain(descriptor_without_main_triple("gone", "B"))
                    .collect(),
            ),
        ),
        ("no header", restriction_fragment("r")),
    ]
}
