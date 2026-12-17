//! The generated ontology, as N-Triples text and as horned-owl's RDF/XML.

use std::fmt::Write as _;

/// The ontology IRI of the generated corpus.
pub const ONTOLOGY: &str = "urn:bench:ontology";
const OWL: &str = "http://www.w3.org/2002/07/owl#";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const SUBCLASS: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
const INTEGER: &str = "http://www.w3.org/2001/XMLSchema#integer";

/// A class hierarchy with existential restrictions and individuals carrying
/// class, object-property and data-property assertions.
pub struct Corpus {
    classes: usize,
    ntriples: String,
}

impl Corpus {
    /// `BENCH_CLASSES` classes, else a small smoke corpus unless `--bench`.
    pub fn from_env() -> Self {
        let benchmarking = std::env::args().any(|argument| argument == "--bench");
        let classes = std::env::var("BENCH_CLASSES")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(if benchmarking { 20_000 } else { 50 });
        Self::new(classes)
    }

    fn new(classes: usize) -> Self {
        let mut text = String::new();
        let mut line = |s: &str, p: &str, o: &str| writeln!(text, "{s} <{p}> {o} .").unwrap();
        line(
            &format!("<{ONTOLOGY}>"),
            RDF_TYPE,
            &format!("<{OWL}Ontology>"),
        );
        line("<urn:bench:p>", RDF_TYPE, &format!("<{OWL}ObjectProperty>"));
        line(
            "<urn:bench:d>",
            RDF_TYPE,
            &format!("<{OWL}DatatypeProperty>"),
        );
        for i in 0..classes {
            let class = format!("<urn:bench:C{i}>");
            let individual = format!("<urn:bench:a{i}>");
            let restriction = format!("_:r{i}");
            line(&class, RDF_TYPE, &format!("<{OWL}Class>"));
            line(&individual, RDF_TYPE, &format!("<{OWL}NamedIndividual>"));
            if i > 0 {
                line(&class, SUBCLASS, &format!("<urn:bench:C{}>", (i - 1) / 2));
            }
            line(&class, SUBCLASS, &restriction);
            line(&restriction, RDF_TYPE, &format!("<{OWL}Restriction>"));
            line(&restriction, &format!("{OWL}onProperty"), "<urn:bench:p>");
            let filler = format!("<urn:bench:C{}>", (i + 1) % classes);
            line(&restriction, &format!("{OWL}someValuesFrom"), &filler);
            line(&individual, RDF_TYPE, &class);
            line(
                &individual,
                "urn:bench:p",
                &format!("<urn:bench:a{}>", (i + 1) % classes),
            );
            line(&individual, "urn:bench:d", &format!("\"{i}\"^^<{INTEGER}>"));
        }
        Self {
            classes,
            ntriples: text,
        }
    }

    pub fn classes(&self) -> usize {
        self.classes
    }

    pub fn ntriples(&self) -> &str {
        &self.ntriples
    }

    /// The parsed triples, in oxrdf's model, which both sides start from.
    pub fn parsed(&self) -> Vec<oxrdf::Triple> {
        oxrdfio::RdfParser::from_format(oxrdfio::RdfFormat::NTriples)
            .for_slice(self.ntriples.as_bytes())
            .map(|quad| oxrdf::Triple::from(quad.expect("valid generated N-Triples")))
            .collect()
    }
}
