//! Each RDF syntax is read with the stack of a Windows program's main thread.

use std::{sync::Arc, thread};

use futures_util::StreamExt;
use iri_rfc3987::Iri;
use owl_rdf_mapping::RdfFormat;
use owl_structural_model::{
    DocumentLocation, DocumentSyntax, FormatInput, NoDeclarations, OntologyFormat, TripleFormat,
};
use rdf_jsonld_codec::JsonLdFormat;
use rdf_line_codec::NTriplesFormat;
use rdf_n3_codec::N3Format;
use rdf_rdfa_codec::RdfaFormat;
use rdf_turtle_codec::TurtleFormat;
use rdf_xml_codec::RdfXmlFormat;
use tokio::runtime::Builder;

/// What Windows gives the main thread. Tests are built without optimisation,
/// which takes the most.
const STACK: usize = 1 << 20;

const TURTLE: &str = "@prefix owl: <http://www.w3.org/2002/07/owl#> .
<http://example.org/s> a owl:Ontology .
<http://example.org/s#C> a owl:Class .
";
const N_TRIPLES: &str = "\
<http://example.org/s> <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> <http://www.w3.org/2002/07/owl#Ontology> .
<http://example.org/s#C> <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> <http://www.w3.org/2002/07/owl#Class> .
";
const RDF_XML: &str = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
    xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="http://example.org/s"/>
  <owl:Class rdf:about="http://example.org/s#C"/>
</rdf:RDF>
"#;
const JSON_LD: &str = r#"{
  "@context": {"owl": "http://www.w3.org/2002/07/owl#"},
  "@graph": [
    {"@id": "http://example.org/s", "@type": "owl:Ontology"},
    {"@id": "http://example.org/s#C", "@type": "owl:Class"}
  ]
}
"#;
const HTML: &str = r#"<!DOCTYPE html>
<html prefix="owl: http://www.w3.org/2002/07/owl#">
<title>Parts</title>
<h1 about="http://example.org/s" typeof="owl:Ontology">Parts</h1>
<p about="http://example.org/s#C" typeof="owl:Class">A part.
</html>
"#;

/// Opens, summarizes and names `text`, as a program does on its main thread.
fn read<T: TripleFormat + 'static>(codec: T, syntax: DocumentSyntax, text: &'static str) {
    let program = async move {
        let location = Iri::parse_owned("http://example.org/file".to_owned()).unwrap();
        let location = DocumentLocation::new(location);
        let input = || FormatInput::new(Arc::<[u8]>::from(text.as_bytes()), &location, syntax);
        let format = RdfFormat::new(codec);
        let opened = format.open(input(), NoDeclarations).await.unwrap();
        assert_eq!(opened.split().1.count().await, 1, "{syntax:?}");
        format.summarize(input()).await.unwrap();
        let name = format.name(input()).await.unwrap().unwrap();
        assert_eq!(
            name.ontology_iri().unwrap().as_str(),
            "http://example.org/s",
            "{syntax:?}"
        );
    };
    let main = move || {
        let runtime = Builder::new_current_thread().build().unwrap();
        runtime.block_on(program);
    };
    let thread = thread::Builder::new().stack_size(STACK).spawn(main);
    thread.unwrap().join().unwrap();
}

#[test]
fn every_syntax_is_read_with_a_stack_of_one_mebibyte() {
    read(TurtleFormat, DocumentSyntax::Turtle, TURTLE);
    read(NTriplesFormat, DocumentSyntax::NTriples, N_TRIPLES);
    read(N3Format, DocumentSyntax::N3, TURTLE);
    read(RdfXmlFormat, DocumentSyntax::RdfXml, RDF_XML);
    read(JsonLdFormat, DocumentSyntax::JsonLd, JSON_LD);
    read(RdfaFormat, DocumentSyntax::Rdfa, HTML);
}
