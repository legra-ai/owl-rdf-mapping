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

fn bytes(limit: usize) -> NonZeroUsize {
    NonZeroUsize::new(limit).expect("fixture limits are positive")
}

async fn parse_fixture(format: &str) -> Result<Axiom, Box<dyn Error>> {
    let mut axiom = None;
    match format {
        "functional" => {
            let mut reader = FunctionalReader::new(
                FUNCTIONAL,
                owl_functional_codec::Limits {
                    token_bytes: bytes(128),
                    prefixes: 0,
                },
            );
            while let Some(event) = reader.next_event().await? {
                match event {
                    Event::Axiom(value) if axiom.is_none() => axiom = Some(*value),
                    Event::Axiom(_) => return Err("fixture emitted multiple axioms".into()),
                    Event::End => return axiom.ok_or_else(|| "fixture emitted no axiom".into()),
                    _ => {}
                }
            }
            return Err("fixture reached EOF without End".into());
        }
        "xml" => {
            let config = Config::new(
                Iri::parse_owned("https://example.org/".into()).expect("valid fixture base"),
                bytes(4096),
            );
            owl_xml_codec::read(XML, &config, async |event| {
                if let OntologyEvent::Axiom(value) = event
                    && axiom.replace(*value).is_some()
                {
                    return Err("fixture emitted multiple axioms");
                }
                Ok(())
            })
            .await
            .map_err(|error| error.to_string())?;
        }
        _ => return Err("expected functional or xml fixture".into()),
    }
    axiom.ok_or_else(|| "fixture emitted no axiom".into())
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
    let axiom = parse_fixture(&format).await?;
    let mut destination = Destination(LineWriter::new(
        tokio::io::stdout(),
        RdfVersion::V11,
        bytes(4096),
        0,
    ));
    emit_axiom(
        &axiom,
        Iri::parse_owned("urn:property-chain:occurrence".into()).expect("valid fixture scope"),
        &Limits::default(),
        &CancellationToken::default(),
        &mut destination,
    )
    .await?;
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
