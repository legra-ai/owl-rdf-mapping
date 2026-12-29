//! `Limits::axiom_bytes` covers what reading and writing an axiom really
//! holds, and an axiom that contains a node many times is bounded.
mod building;
mod counting;
mod repeated;
#[path = "../support/mod.rs"]
mod support;

use std::{collections::HashMap, convert::Infallible, num::NonZeroUsize};

use building::Building;
use counting::Counting;
use owl_rdf_mapping::{
    CancellationToken, DocumentDeclarations, LimitReached, Limits, MappingError, ReadError,
    TripleSink, emit_axiom,
    index::{
        GraphScope, IndexCodecError, IndexedReadError, MemoryQuadIndex, MemoryQuadIndexWriter,
    },
    read_axiom,
};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression, DataRange,
    ObjectPropertyExpression,
};
use rdf_structural_model::{GraphName, Literal, Quad, Subject, Term, Triple};
use support::{OWL, RDF, RDFS, declaration, iri, map_axiom, run, triple, vocab};

fn named(name: &str) -> ClassExpression {
    ClassExpression::named(iri(name))
}

fn below(class: ClassExpression) -> Axiom {
    Axiom::sub_class_of(named("urn:A"), class)
}

/// One axiom for each thing that takes memory.
fn axioms() -> Vec<(&'static str, Axiom)> {
    let some = |filler| {
        ClassExpression::object_some_values_from(
            ObjectPropertyExpression::named(iri("urn:p")),
            filler,
        )
    };
    let note = |value: String| {
        let value = AnnotationValue::Literal(Literal::string(value));
        Annotation::new(iri("urn:note"), value)
    };
    let annotated = |notes| below(named("urn:B")).with_annotations(AxiomAnnotations::new(notes));
    let names = |count| {
        (0..count)
            .map(|it| named(&format!("urn:C{it}")))
            .collect::<Vec<_>>()
    };
    let words = (0..1_000)
        .map(|it| Literal::string(it.to_string()))
        .collect();
    vec![
        ("small", below(named("urn:B"))),
        (
            "list",
            below(ClassExpression::object_union_of(names(1_000)).unwrap()),
        ),
        (
            "depth",
            below((0..60).fold(named("urn:B"), |inner, _| some(inner))),
        ),
        (
            "restrictions",
            below(
                ClassExpression::object_intersection_of(names(500).into_iter().map(some).collect())
                    .unwrap(),
            ),
        ),
        (
            "literals",
            Axiom::datatype_definition(iri("urn:D"), DataRange::data_one_of(words).unwrap()),
        ),
        (
            "annotations",
            annotated((0..500).map(|it| note(it.to_string())).collect()),
        ),
        ("long text", annotated(vec![note("x".repeat(1 << 20))])),
        (
            "nested annotations",
            annotated(
                (0..200)
                    .map(|it| {
                        note(it.to_string())
                            .with_annotations(AxiomAnnotations::new(vec![note("n".into())]))
                    })
                    .collect(),
            ),
        ),
    ]
}

fn declarations() -> [Triple; 3] {
    let datatype = Term::Iri(vocab(RDFS, "Datatype"));
    [
        declaration("urn:p", "ObjectProperty"),
        declaration("urn:note", "AnnotationProperty"),
        triple(Subject::Iri(iri("urn:D")), RDF, "type", datatype),
    ]
}

fn indexed(rows: impl IntoIterator<Item = Triple>) -> MemoryQuadIndex {
    let mut writer = MemoryQuadIndexWriter::new(GraphScope::PerGraph);
    for row in rows {
        writer.push(Quad::new(row, GraphName::Default)).unwrap();
    }
    writer.finish().unwrap()
}

/// The smallest `axiom_bytes` with which `work` succeeds.
fn least(work: impl Fn(&Limits) -> Result<(), MappingError>) -> Limits {
    let within = |bytes: usize| Limits {
        axiom_bytes: NonZeroUsize::new(bytes).unwrap(),
        ..Limits::default()
    };
    let (mut low, mut high) = (1, 64 << 20);
    work(&within(high)).unwrap();
    while high - low > 1 {
        let middle = low.midpoint(high);
        match work(&within(middle)) {
            Ok(()) => high = middle,
            Err(MappingError::Limit(LimitReached::AxiomBytes(_))) => low = middle,
            Err(error) => panic!("{error}"),
        }
    }
    within(high)
}

/// The limit an error is about. A store refuses a term that is larger than
/// what is left before it loads it.
fn mapping<E: Into<TooLarge>>(error: ReadError<E>) -> MappingError {
    match error {
        ReadError::Mapping(error) => error,
        ReadError::Access(error) => {
            let TooLarge = error.into();
            MappingError::Limit(LimitReached::AxiomBytes(NonZeroUsize::MIN))
        }
        ReadError::Declarations(never) => match never {},
    }
}

struct TooLarge;

impl From<Infallible> for TooLarge {
    fn from(never: Infallible) -> Self {
        match never {}
    }
}

impl From<IndexedReadError<IndexCodecError>> for TooLarge {
    fn from(error: IndexedReadError<IndexCodecError>) -> Self {
        assert!(
            matches!(error, IndexedReadError::TermTooLarge { .. }),
            "{error}"
        );
        Self
    }
}

/// Drops what it is given.
struct Written;
impl TripleSink for Written {
    type Error = Infallible;
    async fn emit(&mut self, _: Triple) -> Result<(), Infallible> {
        Ok(())
    }
}

/// The main triple of `axiom` and its triples with the declarations it needs.
fn written(axiom: &Axiom) -> (Triple, Vec<Triple>) {
    let mapped = map_axiom(
        axiom,
        iri("urn:s"),
        &Limits::default(),
        &CancellationToken::default(),
    );
    let mapped = mapped.unwrap();
    let rows = mapped.triples.into_iter().chain(declarations());
    (mapped.root, rows.collect())
}

/// With exactly the bytes that an axiom needs, never more than that is held.
#[test]
fn the_limit_covers_all_that_is_held() {
    let token = CancellationToken::default();
    for (name, axiom) in axioms() {
        let write = |limits: &Limits| {
            run(emit_axiom(
                &axiom,
                iri("urn:s"),
                limits,
                &token,
                &mut Written,
            ))
            .map(drop)
            .map_err(mapping)
        };
        let limits = least(write);
        let (_, writing) = Counting::peak(|| write(&limits).unwrap());
        report(name, "write", &limits, writing);

        let (root, rows) = written(&axiom);
        let index = indexed(rows);
        let store = Building::new(&index);
        let read = |limits: &Limits| {
            run(read_axiom(
                &root,
                &store,
                &DocumentDeclarations,
                limits,
                &token,
            ))
            .map_err(mapping)
        };
        let limits = least(|limits| read(limits).map(drop));
        let (found, reading) = Counting::peak(|| read(&limits).unwrap());
        assert!(found == axiom, "{name}");
        report(name, "read", &limits, reading);
    }
}

fn report(name: &str, way: &str, limits: &Limits, held: usize) {
    let limit = limits.axiom_bytes.get();
    println!("{name}, {way}: {held} bytes held, {limit} charged");
    assert!(
        held <= limit,
        "{name}, {way}: {held} bytes held, {limit} allowed"
    );
}

/// The mapping has no limit on queries: an axiom asks for a fixed number for
/// each of its triples, and once more for each annotation of its terms. Only
/// the store decides how many of those it offers, and what is passed over is
/// not held.
#[test]
fn queries_follow_from_the_triples_of_the_axiom() {
    for (name, axiom) in axioms() {
        let (root, rows) = written(&axiom);
        // This store has only `query`, so it offers for every annotated triple
        // all annotations of its subject.
        let mut offered = HashMap::new();
        for row in &rows {
            if row.predicate() == &vocab(OWL, "annotatedSource") {
                *offered.entry(row.object().clone()).or_insert(0_usize) += 1;
            }
        }
        let passed: usize = offered.values().map(|count| count * count).sum();
        let triples = rows.len();
        let index = indexed(rows);
        let store = Building::new(&index);
        let (limits, token) = (Limits::default(), CancellationToken::default());
        run(read_axiom(
            &root,
            &store,
            &DocumentDeclarations,
            &limits,
            &token,
        ))
        .unwrap();
        let queries = store.queries();
        println!("{name}: {queries} queries, {triples} triples, {passed} annotations offered");
        assert!(queries <= 2 * triples + passed, "{name}: {queries}");
    }
}
