//! Reification descriptors whose annotated triple is not in the graph.
//!
//! Mapping §3.2.2 Table 10 (annotations of annotations) and §3.2.5
//! Table 17 (annotated axioms) match a descriptor `_:x` only together
//! with the triple `s p o` it annotates. A descriptor of a triple the
//! graph does not hold matches no pattern, so its triples are never
//! removed from G, and §3.2.5 ends: "At the end of this process, the graph
//! G MUST be empty." Each of its triples is therefore refused, as
//! `MappingError::AnnotatedTripleAbsent`, on both routes.
use rdf_structural_model::{Literal, Term, Triple};

use crate::graphs;
use crate::routes::{Reported, Tracked, indexed};
use crate::support::{OWL, RDFS, triple, vocab};

const ABSENT: &str = "AnnotatedTripleAbsent";

async fn both(triples: Vec<Triple>) -> [(&'static str, Reported); 2] {
    [
        ("index", indexed(triples.clone()).await),
        ("tracked", Tracked::read(triples).await.reported),
    ]
}

fn on_header(extra: &[Triple]) -> Vec<Triple> {
    graphs::header()
        .into_iter()
        .chain(extra.iter().cloned())
        .collect()
}

/// Every triple of `descriptor`, and nothing else, is refused as the
/// annotation of an absent triple.
fn assert_only_descriptor_refused(route: &str, reported: &Reported, descriptor: &[Triple]) {
    for triple in descriptor {
        assert!(
            reported.refuses(ABSENT, triple),
            "{route}: not refused as {ABSENT}: {triple:?}\n{:#?}",
            reported.refusals
        );
    }
    assert_eq!(
        reported.refusals.len(),
        descriptor.len(),
        "{route}: {:#?}",
        reported.refusals
    );
    assert_eq!(reported.terminal, None, "{route}");
}

/// The source `A` has an axiom of its own (its declaration), whose decode
/// reads the descriptors of `A`. This one annotates `A rdfs:subClassOf B`,
/// which the graph does not hold: before the fix the declaration's decode
/// marked it consumed and it was never reported.
#[tokio::test(flavor = "multi_thread")]
async fn a_descriptor_for_an_absent_triple_of_a_mapped_subject_is_reported() {
    let descriptor = graphs::descriptor_without_main_triple("d", "A");
    for (route, reported) in both(on_header(&descriptor)).await {
        assert_only_descriptor_refused(route, &reported, &descriptor);
        assert_eq!(reported.items.len(), graphs::header().len(), "{route}");
    }
}

/// The source has no triple at all.
#[tokio::test(flavor = "multi_thread")]
async fn a_descriptor_of_an_unstated_subject_is_reported() {
    let descriptor = graphs::descriptor_without_main_triple("d", "Unstated");
    for (route, reported) in both(on_header(&descriptor)).await {
        assert_only_descriptor_refused(route, &reported, &descriptor);
    }
}

/// Two descriptors of the same source: one annotates an axiom the graph
/// holds and stays with it, the other annotates an absent triple and is
/// refused. Read in either order.
#[tokio::test(flavor = "multi_thread")]
async fn a_matching_descriptor_keeps_its_axiom_beside_an_absent_one() {
    let axiom = graphs::annotated_subclass("kept", "A", "B");
    let absent = graphs::descriptor_without_main_triple("gone", "A")
        .into_iter()
        .map(|row| retarget(row, "C"))
        .collect::<Vec<_>>();
    for flip in [false, true] {
        let mut extra = if flip { absent.clone() } else { axiom.clone() };
        extra.extend(if flip { axiom.clone() } else { absent.clone() });
        for (route, reported) in both(on_header(&extra)).await {
            assert_only_descriptor_refused(route, &reported, &absent);
            assert!(
                reported
                    .items
                    .iter()
                    .any(|item| item.contains("SubClassOf") && item.contains("\"why\"")),
                "{route}: the axiom lost its annotation: {:#?}",
                reported.items
            );
        }
    }
}

/// Point a descriptor's `owl:annotatedTarget` at class `local`.
fn retarget(row: Triple, local: &str) -> Triple {
    if row.predicate() == &vocab(OWL, "annotatedTarget") {
        let (subject, _, _) = row.into_parts();
        triple(subject, OWL, "annotatedTarget", graphs::named(local))
    } else {
        row
    }
}

/// Table 10: an `owl:Annotation` descriptor of an ontology annotation the
/// graph does not hold, beside an ontology annotation it does hold.
#[tokio::test(flavor = "multi_thread")]
async fn an_annotation_descriptor_of_an_absent_ontology_annotation_is_reported() {
    let ontology = graphs::header()[0].subject().clone();
    let comment = |text: &str| Term::Literal(Literal::string(text));
    let stated = triple(ontology.clone(), RDFS, "comment", comment("stated"));
    let descriptor = graphs::annotation_descriptor(
        "n",
        crate::support::term(&ontology),
        vocab(RDFS, "comment"),
        comment("absent"),
    );
    let mut extra = vec![stated];
    extra.extend(descriptor.clone());
    for (route, reported) in both(on_header(&extra)).await {
        assert_only_descriptor_refused(route, &reported, &descriptor);
    }
}

/// A descriptor whose annotated triple is in the graph, but is no axiom's
/// main triple with annotations (here a triple of a refused restriction),
/// stays a plain left-over: its triple is not absent.
#[tokio::test(flavor = "multi_thread")]
async fn a_descriptor_of_a_present_triple_is_left_over_not_absent() {
    let fragment = graphs::restriction_fragment("r");
    let descriptor = graphs::annotation_descriptor(
        "n",
        crate::support::term(fragment[1].subject()),
        fragment[1].predicate().clone(),
        fragment[1].object().clone(),
    );
    let mut extra = fragment.clone();
    extra.extend(descriptor.clone());
    for (route, reported) in both(on_header(&extra)).await {
        assert_eq!(reported.refused_as(ABSENT), 0, "{route}");
        for triple in fragment.iter().chain(&descriptor) {
            assert!(
                reported.refuses("Unconsumed", triple),
                "{route}: {triple:?}"
            );
        }
    }
}
