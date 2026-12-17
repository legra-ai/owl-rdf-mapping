//! The corpus in every form a subject starts from, prepared outside the
//! measurement.

use owl_structural_model::Axiom;
use rdf_structural_model::Triple;
use tokio::runtime::Runtime;

use crate::{
    convert,
    corpus::Corpus,
    horned,
    measure::{Measurement, PeakAllocator},
    ours,
    subjects::Subject,
};

pub struct Workload {
    pub corpus: Corpus,
    /// The parsed corpus in this crate's RDF model.
    pub triples: Vec<Triple>,
    /// The corpus axioms in this crate's structural model, for `write`.
    pub axioms: Vec<Axiom>,
    /// The corpus as horned-owl's ontology, for `write`.
    ontology: horned::Mapped,
    /// horned-owl's RDF/XML rendering of the corpus, for `read-rdfxml`.
    pub rdfxml: Vec<u8>,
}

impl Workload {
    pub fn new(corpus: Corpus, runtime: &Runtime) -> Self {
        let scope = convert::document_scope();
        let triples: Vec<Triple> = corpus
            .parsed()
            .iter()
            .map(|triple| convert::triple(triple, &scope))
            .collect();
        let axioms = ours::read(runtime, triples.clone());
        let ontology = horned::ontology(corpus.ntriples());
        let rdfxml = horned::rdfxml(&ontology);
        Self {
            corpus,
            triples,
            axioms,
            ontology,
            rdfxml,
        }
    }

    /// Run `subject` once, outside any measurement, for a profiler.
    pub fn run(&self, runtime: &Runtime, subject: Subject) -> usize {
        match subject {
            Subject::OursRead => ours::read(runtime, self.triples.clone()).len(),
            Subject::HornedRead => horned::read(horned::parsed(self.corpus.ntriples())),
            Subject::OursReadRdfXml => ours::read_rdfxml(runtime, &self.rdfxml).len(),
            Subject::HornedReadRdfXml => horned::read_rdfxml(&self.rdfxml),
            Subject::OursWrite => ours::write(runtime, &self.axioms),
            Subject::HornedWrite => horned::write_triples(&self.ontology),
        }
    }

    pub fn measure(
        &self,
        allocator: &PeakAllocator,
        runtime: &Runtime,
        subject: Subject,
    ) -> Measurement {
        let operation = subject.operation();
        let bytes = self.corpus.ntriples().len();
        let xml = self.rdfxml.len();
        match subject {
            Subject::OursRead => Measurement::take(
                allocator,
                operation,
                subject,
                bytes,
                || self.triples.clone(),
                |triples| ours::read(runtime, triples).len(),
            ),
            Subject::HornedRead => Measurement::take(
                allocator,
                operation,
                subject,
                bytes,
                || horned::parsed(self.corpus.ntriples()),
                horned::read,
            ),
            Subject::OursReadRdfXml => Measurement::take(
                allocator,
                operation,
                subject,
                xml,
                || (),
                |()| ours::read_rdfxml(runtime, &self.rdfxml).len(),
            ),
            Subject::HornedReadRdfXml => Measurement::take(
                allocator,
                operation,
                subject,
                xml,
                || (),
                |()| horned::read_rdfxml(&self.rdfxml),
            ),
            Subject::OursWrite => Measurement::take(
                allocator,
                operation,
                subject,
                bytes,
                || (),
                |()| ours::write(runtime, &self.axioms),
            ),
            Subject::HornedWrite => Measurement::take(
                allocator,
                operation,
                subject,
                bytes,
                || (),
                |()| horned::write_triples(&self.ontology),
            ),
        }
    }
}
