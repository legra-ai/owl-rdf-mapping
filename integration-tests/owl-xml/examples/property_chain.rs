use std::{error::Error, num::NonZeroUsize, process::ExitCode};

use iri_rfc3987::Iri;
use owl_functional_codec::{Event, FunctionalReader};
use owl_rdf_mapping::{CancellationToken, Limits, TripleSink, emit_axiom};
use owl_structural_model::Axiom;
use owl_xml_codec::{Config, OntologyEvent};
use rdf_line_codec::{LineWriter, RdfVersion, WriteError};

const FUNCTIONAL: &[u8] = b"Ontology(SubObjectPropertyOf(
    ObjectPropertyChain(<urn:p> <urn:q> <urn:p>) <urn:out>))";
const XML: &[u8] = br#"<Ontology xmlns="http://www.w3.org/2002/07/owl#">
    <SubObjectPropertyOf>
      <ObjectPropertyChain>
        <ObjectProperty IRI="urn:p"/>
        <ObjectProperty IRI="urn:q"/>
        <ObjectProperty IRI="urn:p"/>
      </ObjectPropertyChain>
      <ObjectProperty IRI="urn:out"/>
    </SubObjectPropertyOf>
</Ontology>"#;

const DOMAIN_RANGE_FUNCTIONAL: &[u8] = b"Ontology(
    ObjectPropertyDomain(<urn:p> <urn:Domain>)
    ObjectPropertyRange(<urn:p> <urn:Range>))";
const DOMAIN_RANGE_XML: &[u8] = br#"<Ontology xmlns="http://www.w3.org/2002/07/owl#">
    <ObjectPropertyDomain><ObjectProperty IRI="urn:p"/><Class IRI="urn:Domain"/></ObjectPropertyDomain>
    <ObjectPropertyRange><ObjectProperty IRI="urn:p"/><Class IRI="urn:Range"/></ObjectPropertyRange>
</Ontology>"#;

fn bytes(limit: usize) -> NonZeroUsize {
    NonZeroUsize::new(limit).expect("fixture limits are positive")
}

async fn parse_fixture(format: &str, fixture: &str) -> Result<Vec<Axiom>, Box<dyn Error>> {
    let (input, expected) = match (format, fixture) {
        ("functional", "chain") => (FUNCTIONAL, 1),
        ("xml", "chain") => (XML, 1),
        ("functional", "domain-range") => (DOMAIN_RANGE_FUNCTIONAL, 2),
        ("xml", "domain-range") => (DOMAIN_RANGE_XML, 2),
        _ => {
            return Err(
                "expected functional or xml syntax and chain or domain-range fixture".into(),
            );
        }
    };
    let mut axioms = Vec::with_capacity(expected);
    if format == "functional" {
        let mut reader = FunctionalReader::new(
            input,
            owl_functional_codec::Limits {
                token_bytes: bytes(128),
                prefixes: 0,
            },
        );
        loop {
            match reader.next_event().await? {
                Some(Event::Axiom(value)) if axioms.len() < expected => axioms.push(*value),
                Some(Event::Axiom(_)) => return Err("fixture emitted too many axioms".into()),
                Some(Event::End) => break,
                None => return Err("fixture reached EOF without End".into()),
                _ => {}
            }
        }
    } else {
        let config = Config::new(
            Iri::parse_owned("https://example.org/".into()).expect("valid fixture base"),
            bytes(4096),
        );
        let mut reader = owl_xml_codec::OwlXmlReader::new(input, config);
        while let Some(event) = reader
            .next_event()
            .await
            .map_err(|error| error.to_string())?
        {
            if let OntologyEvent::Axiom(value) = event {
                if axioms.len() == expected {
                    return Err("fixture emitted too many axioms".into());
                }
                axioms.push(*value);
            }
        }
    }
    if axioms.len() != expected {
        return Err("fixture emitted too few axioms".into());
    }
    Ok(axioms)
}

struct Destination(LineWriter<tokio::io::Stdout>);

impl TripleSink for Destination {
    type Error = WriteError;

    async fn emit(&mut self, triple: rdf_structural_model::Triple) -> Result<(), WriteError> {
        self.0.stage_ntriple(&triple)?;
        self.0.flush().await
    }
}

async fn run() -> Result<(), Box<dyn Error>> {
    let format = std::env::args().nth(1).ok_or("missing fixture syntax")?;
    let fixture = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "chain".to_owned());
    let axioms = parse_fixture(&format, &fixture).await?;
    let mut destination = Destination(LineWriter::new(
        tokio::io::stdout(),
        RdfVersion::V11,
        bytes(4096),
        0,
    ));
    for (index, axiom) in axioms.iter().enumerate() {
        emit_axiom(
            axiom,
            Iri::parse_owned(format!("urn:fixture:{fixture}:{index}"))
                .expect("valid fixture scope"),
            &Limits::default(),
            &CancellationToken::default(),
            &mut destination,
        )
        .await?;
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
