//! One W3C RDF/XML fixture, parsed and reverse-mapped as a whole document.
use std::path::PathBuf;

use iri_rfc3987::Iri;
use owl_rdf_mapping::index::{GraphScope, IndexedGraph, MemoryQuadIndexWriter, QuadIndex};
use owl_rdf_mapping::{
    CancellationToken, DocumentDeclarations, DocumentItem, DocumentReader, Limits, MappingError,
    WithoutLeftoverDetection,
};
use owl_structural_model::Axiom;
use rdf_structural_model::{BlankNodeId, GraphName, Literal, Quad, Subject, Term, Triple};

use crate::support::{Graph, run};

/// A W3C test document under `tests/fixtures/w3c`.
pub struct Fixture(&'static str);

impl Fixture {
    pub const fn new(file: &'static str) -> Self {
        Self(file)
    }

    /// Every fixture file name.
    pub fn all() -> Vec<&'static str> {
        let directory: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests", "fixtures", "w3c"]
            .iter()
            .collect();
        // bounded: the fixture directory.
        let mut names: Vec<&'static str> = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| &*entry.unwrap().file_name().into_string().unwrap().leak())
            .filter(|name| name.ends_with(".rdf"))
            .collect();
        names.sort_unstable();
        names
    }

    fn path(&self) -> PathBuf {
        [
            env!("CARGO_MANIFEST_DIR"),
            "tests",
            "fixtures",
            "w3c",
            self.0,
        ]
        .iter()
        .collect()
    }

    /// The document's triples, in this crate's RDF model.
    pub fn triples(&self) -> Vec<Triple> {
        let bytes = std::fs::read(self.path()).unwrap();
        let scope = Iri::parse_owned(format!("urn:w3c:{}", self.0)).unwrap();
        // bounded: one W3C test document of a few dozen triples.
        oxrdfio::RdfParser::from_format(oxrdfio::RdfFormat::RdfXml)
            .for_slice(&bytes)
            .map(|quad| Converted(&scope).triple(&oxrdf::Triple::from(quad.unwrap())))
            .collect()
    }

    /// Every entry of the document, as the reader streams it.
    pub fn entries(&self) -> Vec<(Triple, Result<DocumentItem, MappingError>)> {
        Self::read(self.triples())
    }

    /// Every entry of the document graph made of `triples`.
    pub fn read(triples: Vec<Triple>) -> Vec<(Triple, Result<DocumentItem, MappingError>)> {
        let graph = Graph::new(triples);
        let limits = Limits::default();
        let cancellation = CancellationToken::default();
        let graph = WithoutLeftoverDetection::new(graph);
        let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
        // bounded: one W3C test document.
        let mut entries = Vec::new();
        while let Some(entry) = run(reader.next()).unwrap() {
            let (root, outcome) = entry.into_parts();
            entries.push((root.to_triple(), outcome));
        }
        entries
    }

    /// Every entry of the document read through an in-memory index, which
    /// keeps consumed marks and so reports leftover triples.
    pub fn indexed_entries(&self) -> Vec<(Triple, Result<DocumentItem, MappingError>)> {
        Self::index_and_read(self.triples())
    }

    /// Every entry of the document graph made of `triples`, read through an
    /// in-memory index.
    pub fn index_and_read(
        triples: Vec<Triple>,
    ) -> Vec<(Triple, Result<DocumentItem, MappingError>)> {
        let mut writer = MemoryQuadIndexWriter::new(GraphScope::Union);
        for triple in triples {
            writer.push(Quad::new(triple, GraphName::Default)).unwrap();
        }
        run(Self::read_indexed(&writer.finish().unwrap()))
    }

    /// The document read back through `index`, which holds its triples.
    pub async fn read_indexed<I: QuadIndex>(
        index: &I,
    ) -> Vec<(Triple, Result<DocumentItem, MappingError>)>
    where
        I::Error: std::fmt::Debug,
    {
        let graph = IndexedGraph::new(index, GraphName::Default);
        let limits = Limits::default();
        let cancellation = CancellationToken::default();
        let mut reader = DocumentReader::new(&graph, &DocumentDeclarations, &limits, &cancellation);
        // bounded: one W3C test document.
        let mut entries = Vec::new();
        while let Some(entry) = reader.next().await.unwrap() {
            let (root, outcome) = entry.into_parts();
            entries.push((root.to_triple(), outcome));
        }
        entries
    }

    /// The triples the indexed read reports as left over.
    pub fn leftovers(&self) -> Vec<Triple> {
        Self::unconsumed(self.indexed_entries())
    }

    /// The roots of `entries` refused as left over.
    pub fn unconsumed(entries: Vec<(Triple, Result<DocumentItem, MappingError>)>) -> Vec<Triple> {
        entries
            .into_iter()
            .filter(|(_, outcome)| matches!(outcome, Err(MappingError::Unconsumed)))
            .map(|(root, _)| root)
            .collect()
    }

    /// Every axiom of the document; any refused root fails the test.
    pub fn axioms(&self) -> Vec<Axiom> {
        self.entries()
            .into_iter()
            .filter_map(|(root, outcome)| {
                match outcome.unwrap_or_else(|error| panic!("{}: {root:?}: {error}", self.0)) {
                    DocumentItem::Axiom(axiom) => Some(*axiom),
                    DocumentItem::Ontology(_) | DocumentItem::Header(_) => None,
                }
            })
            .collect()
    }
}

/// oxrdf terms in this crate's model, blank nodes scoped to one document.
struct Converted<'a>(&'a Iri<String>);

impl Converted<'_> {
    fn iri(node: &oxrdf::NamedNode) -> Iri<String> {
        Iri::parse_owned(node.as_str().to_owned()).unwrap()
    }

    fn blank(&self, node: &oxrdf::BlankNode) -> BlankNodeId {
        BlankNodeId::try_new(self.0.clone(), node.as_str().to_owned()).unwrap()
    }

    fn triple(&self, parsed: &oxrdf::Triple) -> Triple {
        let subject = match &parsed.subject {
            oxrdf::NamedOrBlankNode::NamedNode(node) => Subject::Iri(Self::iri(node)),
            oxrdf::NamedOrBlankNode::BlankNode(node) => Subject::BlankNode(self.blank(node)),
        };
        let object = match &parsed.object {
            oxrdf::Term::NamedNode(node) => Term::Iri(Self::iri(node)),
            oxrdf::Term::BlankNode(node) => Term::BlankNode(self.blank(node)),
            oxrdf::Term::Literal(literal) if literal.language().is_none() => Term::Literal(
                Literal::typed(literal.value(), Self::iri(&literal.datatype().into_owned()))
                    .unwrap(),
            ),
            other => panic!("fixture term not supported by this bridge: {other}"),
        };
        Triple::new(subject, Self::iri(&parsed.predicate), object)
    }
}
