//! horned-owl's RDF reader and writer (`horned_owl::io::rdf`).

use std::io;

use horned_owl::{
    io::{
        ParserConfiguration, RDFParserConfiguration,
        rdf::{
            reader::{ConcreteRDFOntology, OntologyParser},
            writer::{RDFWriterConfiguration, write, write_to_rdf_formatter_with_config},
        },
    },
    model::{Build, HigherKinded, RcAnnotatedComponent, RcStr},
    ontology::component_mapped::ComponentMappedOntology,
};
use horned_pretty_rdf::{PTriple, RdfFormatter};

pub type Ontology = ConcreteRDFOntology<RcStr, RcAnnotatedComponent>;
pub type Parser = OntologyParser<RcStr, RcAnnotatedComponent, Ontology, Build<RcStr>>;
pub type Mapped = ComponentMappedOntology<RcStr, RcAnnotatedComponent>;

/// Parse `ntriples` into horned-owl's triples, ready for the mapping step.
pub fn parsed(ntriples: &str) -> Parser {
    Parser::from_bufread_with_format(
        &mut ntriples.as_bytes(),
        ParserConfiguration::new(Build::new_rc()),
        oxrdfio::RdfFormat::NTriples,
    )
    .unwrap()
}

/// The axiom count of a parse that left nothing unmapped.
fn axioms(
    (ontology, incomplete): (
        Ontology,
        horned_owl::io::rdf::reader::IncompleteParse<RcStr>,
    ),
) -> usize {
    assert!(incomplete.is_complete(), "horned-owl left triples unmapped");
    ontology
        .i()
        .iter()
        .filter(|component| component.component.is_axiom())
        .count()
}

/// Map already parsed triples to an ontology.
pub fn read(parser: Parser) -> usize {
    axioms(parser.parse().unwrap())
}

/// Parse RDF/XML and map it, end to end.
pub fn read_rdfxml(rdfxml: &[u8]) -> usize {
    let config = RDFParserConfiguration::from(ParserConfiguration::new(Build::new_rc()));
    axioms(horned_owl::io::rdf::reader::read(&mut io::BufReader::new(rdfxml), config).unwrap())
}

/// The ontology mapped from `ntriples`, as the writer takes it.
pub fn ontology(ntriples: &str) -> Mapped {
    parsed(ntriples).parse().unwrap().0.into()
}

/// horned-owl's RDF/XML rendering of `ontology`.
pub fn rdfxml(ontology: &Mapped) -> Vec<u8> {
    write(Vec::new(), ontology, None).unwrap()
}

/// A formatter that counts the triples it is given.
#[derive(Default)]
struct Counter(usize);

/// The triple count, as the writer type `RdfFormatter` requires.
struct Triples(usize);

impl io::Write for Triples {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl RdfFormatter<RcStr, Triples> for Counter {
    fn format(&mut self, _: PTriple<RcStr>) -> Result<(), io::Error> {
        self.0 += 1;
        Ok(())
    }

    fn finish(self) -> Result<Triples, io::Error> {
        Ok(Triples(self.0))
    }
}

/// The triples horned-owl's RDF writer forms for `ontology`.
pub fn write_triples(ontology: &Mapped) -> usize {
    write_to_rdf_formatter_with_config(
        ontology,
        Counter::default(),
        RDFWriterConfiguration::default(),
    )
    .unwrap()
    .0
}
