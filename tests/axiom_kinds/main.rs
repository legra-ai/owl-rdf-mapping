//! Every axiom family of OWL 2, mapped to RDF and back.
//!
//! The samples are chosen by an exhaustive match over [`AxiomKind`], so a
//! family cannot be left out. Each axiom goes forward through `emit_axiom` and
//! comes back twice: from its main triple through `read_axiom`, and as part of
//! a whole document, where every triple must be accounted for.
#[path = "../support/mod.rs"]
mod support;

mod samples;
mod terms;

use owl_rdf_mapping::index::{
    GraphDocumentReader, GraphScope, IndexedGraph, MemoryQuadIndexWriter,
};
use owl_rdf_mapping::{CancellationToken, DocumentDeclarations, DocumentItem, Limits, read_axiom};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, AxiomKind, Entity, OntologyId, OwlLiteral,
};
use rdf_structural_model::{GraphName, Quad, Term, Triple};

use samples::{Case, Main};
use support::*;

/// What a document around the axiom declares.
struct Document {
    declarations: Vec<Axiom>,
}

impl Document {
    fn new() -> Self {
        let entities = [
            Entity::class(iri("urn:A")),
            Entity::class(iri("urn:B")),
            Entity::class(iri("urn:C")),
            Entity::object_property(iri("urn:p")),
            Entity::object_property(iri("urn:q")),
            Entity::object_property(iri("urn:r")),
            Entity::data_property(iri("urn:d")),
            Entity::data_property(iri("urn:e")),
            Entity::data_property(iri("urn:f")),
            Entity::annotation_property(iri("urn:note")),
            Entity::annotation_property(iri("urn:remark")),
            Entity::datatype(iri("urn:D")),
        ];
        Self {
            declarations: entities.into_iter().map(Axiom::declaration).collect(),
        }
    }

    /// The header and the declarations, as an independent writer would state
    /// them.
    fn triples(&self) -> Vec<Triple> {
        let mut triples = vec![declaration("urn:ontology", "Ontology")];
        for (at, axiom) in self.declarations.iter().enumerate() {
            triples.extend(forward(axiom, &format!("urn:declaration:{at}")).triples);
        }
        triples
    }

    /// All axioms of the document that also has these triples. Any refusal,
    /// also of a triple that no axiom accounts for, fails the test.
    async fn read_with(&self, triples: Vec<Triple>) -> Vec<Axiom> {
        let mut writer = MemoryQuadIndexWriter::new(GraphScope::Union);
        for triple in self.triples().into_iter().chain(triples) {
            writer.push(Quad::new(triple, GraphName::Default)).unwrap();
        }
        let index = writer.finish().unwrap();
        let graph = IndexedGraph::new(&index, GraphName::Default);
        let (limits, cancellation) = (Limits::default(), CancellationToken::default());
        let mut reader =
            GraphDocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
        // bounded: one test document.
        let mut axioms = Vec::new();
        while let Some(entry) = reader.next().await.unwrap() {
            let (root, outcome) = entry.into_parts().1.into_parts();
            match outcome.unwrap_or_else(|error| panic!("{error} at {:?}", root.to_triple())) {
                DocumentItem::Ontology(id) => {
                    assert_eq!(id, OntologyId::named(iri("urn:ontology")));
                }
                DocumentItem::Axiom(axiom) => axioms.push(*axiom),
                DocumentItem::Header(item) => panic!("{item:?}"),
            }
        }
        axioms
    }
}

fn forward(axiom: &Axiom, scope: &str) -> MappedAxiom {
    map_axiom(
        axiom,
        iri(scope),
        &Limits::default(),
        &CancellationToken::default(),
    )
    .unwrap_or_else(|error| panic!("{axiom:?}: {error}"))
}

/// An annotation that has one itself.
fn annotations() -> AxiomAnnotations {
    AxiomAnnotations::new(vec![
        Annotation::new(
            iri("urn:note"),
            AnnotationValue::Literal(OwlLiteral::string("evidence")),
        )
        .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("urn:remark"),
            AnnotationValue::Iri(iri("urn:source")),
        )])),
    ])
}

/// The case as it is, and with annotations on each axiom.
fn variants(case: Case) -> [Case; 2] {
    let annotated = Case {
        axiom: case.axiom.clone().with_annotations(annotations()),
        back: case
            .back
            .iter()
            .map(|axiom| axiom.clone().with_annotations(annotations()))
            .collect(),
        main: case.main.clone(),
    };
    [case, annotated]
}

/// Mapping Table 1 gives the main triple of each family.
#[test]
fn every_axiom_kind_has_the_main_triple_of_table_1() {
    for kind in AxiomKind::ALL {
        for case in Case::of(kind).into_iter().flat_map(variants) {
            assert_eq!(case.axiom.kind(), kind);
            let mapped = forward(&case.axiom, "urn:fresh");
            assert!(mapped.triples.contains(&mapped.root), "{kind:?}");
            let expected = match &case.main {
                Main::Predicate(predicate) => mapped.root.predicate() == predicate,
                Main::Type(class) => {
                    mapped.root.predicate() == &vocab(RDF, "type")
                        && mapped.root.object() == &Term::Iri(class.clone())
                }
                Main::Exactly(triple) => mapped.root == **triple,
            };
            assert!(expected, "{:?}: {:?}", case.axiom, mapped.root);
        }
    }
}

#[test]
fn every_axiom_kind_comes_back_from_its_main_triple() {
    let document = Document::new().triples();
    for kind in AxiomKind::ALL {
        for case in Case::of(kind).into_iter().flat_map(variants) {
            let mapped = forward(&case.axiom, "urn:fresh");
            let mut rows = document.clone();
            for triple in mapped.triples {
                if !rows.contains(&triple) {
                    rows.push(triple);
                }
            }
            let read = run(read_axiom(
                &mapped.root,
                &Graph::new(rows),
                &DocumentDeclarations,
                &Limits::default(),
                &CancellationToken::default(),
            ))
            .unwrap_or_else(|error| panic!("{:?}: {error:?}", case.axiom));
            // The last triple of a chain is its main triple.
            assert_eq!(Some(&read), case.back.last(), "{:?}", case.axiom);
        }
    }
}

#[tokio::test]
async fn every_axiom_kind_comes_back_from_a_whole_document() {
    let document = Document::new();
    let declared = document.read_with(Vec::new()).await;
    assert_same(&declared, &document.declarations, "the declarations");
    for kind in AxiomKind::ALL {
        for case in Case::of(kind).into_iter().flat_map(variants) {
            let mapped = forward(&case.axiom, "urn:fresh");
            let read = document.read_with(mapped.triples).await;
            let expected: Vec<Axiom> = document
                .declarations
                .iter()
                .chain(&case.back)
                .cloned()
                .collect();
            assert_same(&read, &expected, &format!("{:?}", case.axiom));
        }
    }
}

/// All families in one document: none takes a triple of another.
#[tokio::test]
async fn all_axiom_kinds_come_back_from_one_document() {
    let document = Document::new();
    let mut triples = Vec::new();
    let mut expected = document.declarations.clone();
    for kind in AxiomKind::ALL {
        let Some(case) = Case::of(kind).into_iter().next() else {
            panic!("{kind:?} has no sample");
        };
        triples.extend(forward(&case.axiom, &format!("urn:fresh:{kind:?}")).triples);
        expected.extend(case.back);
    }
    let read = document.read_with(triples).await;
    assert_same(&read, &expected, "all families");
}

/// A document has no order.
fn assert_same(read: &[Axiom], expected: &[Axiom], case: &str) {
    let mut left = read.to_vec();
    let mut missing = Vec::new();
    for axiom in expected {
        match left.iter().position(|candidate| candidate == axiom) {
            Some(at) => drop(left.swap_remove(at)),
            None => missing.push(axiom),
        }
    }
    assert!(
        missing.is_empty() && left.is_empty(),
        "{case}:\nmissing {missing:#?}\nnot expected {left:#?}"
    );
}
