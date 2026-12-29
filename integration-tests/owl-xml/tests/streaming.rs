//! Exercise the public mapper at a real streaming OWL/XML consumer boundary.
use iri_rfc3987::Iri;
mod support;
use owl_rdf_mapping::{CancellationToken, Limits, TripleSink, emit_axiom};
use owl_xml_codec::{Config, OntologyEvent};
use rdf_structural_model::{Subject, Term, Triple};
use std::{
    convert::Infallible,
    future::{Future, pending},
    num::NonZeroUsize,
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};
use support::{Ingestion, map_axiom, read};
use tokio::io::{AsyncRead, ReadBuf};

fn iri(value: &str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).unwrap()
}
fn config() -> Config {
    Config::new(
        iri("https://example.org/"),
        NonZeroUsize::new(65536).unwrap(),
    )
}

#[tokio::test]
async fn xml_axioms_map_to_shared_rdf_values_without_collecting_the_ontology() {
    let xml = br#"<Ontology xmlns="http://www.w3.org/2002/07/owl#" xml:base="https://example.org/">
      <Prefix name="ex" IRI="https://example.org/terms#"/>
      <Declaration><Class abbreviatedIRI="ex:Book"/></Declaration>
      <SubClassOf><Class abbreviatedIRI="ex:Book"/><Class IRI="Thing"/></SubClassOf>
    </Ontology>"#;
    let mut occurrence = 0;
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    let mut observed = Vec::new();
    let mut metadata = Vec::new();
    read(xml.as_slice(), &config(), async |event| {
        match event {
            OntologyEvent::Axiom(axiom) => {
                // Each occurrence owns a fresh blank-node scope, including equal axioms.
                occurrence += 1;
                let scope = iri(&format!("urn:test:xml-mapping:{occurrence}"));
                let mapped = map_axiom(&axiom, scope, &limits, &cancellation)
                    .await
                    .unwrap();
                // Only the test destination collects; mapping retains one axiom at a time.
                observed.extend(mapped.triples);
            }
            metadata_event => metadata.push(metadata_event),
        }
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(metadata.len(), 2);
    assert_eq!(
        metadata[0],
        OntologyEvent::Ontology(owl_structural_model::OntologyId::anonymous())
    );
    assert!(matches!(
        &metadata[1],
        OntologyEvent::Prefix { name, iri: prefix }
            if name.as_str() == "ex" && prefix == &iri("https://example.org/terms#")
    )); // Ontology identity and prefixes stay with the caller, outside axiom mapping.
    assert_eq!(
        observed,
        vec![
            Triple::new(
                Subject::Iri(iri("https://example.org/terms#Book")),
                iri("http://www.w3.org/1999/02/22-rdf-syntax-ns#type"),
                Term::Iri(iri("http://www.w3.org/2002/07/owl#Class"))
            ),
            Triple::new(
                Subject::Iri(iri("https://example.org/terms#Book")),
                iri("http://www.w3.org/2000/01/rdf-schema#subClassOf"),
                Term::Iri(iri("https://example.org/Thing"))
            ),
        ]
    );
}

struct Measured<'a> {
    bytes: &'a [u8],
    count: &'a Cell<usize>,
}
impl AsyncRead for Measured<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.bytes).poll_read(cx, buf);
        self.count
            .set(self.count.get() + buf.filled().len() - before);
        result
    }
}

#[test]
fn stalled_rdf_destination_stops_later_xml_axioms_and_read_ahead() {
    let mut xml = br#"<Ontology xmlns="http://www.w3.org/2002/07/owl#"><Declaration><Class IRI="urn:first"/></Declaration>"#.to_vec();
    xml.extend(std::iter::repeat_n(b' ', 16384));
    xml.extend_from_slice(br#"<Declaration><Class IRI="urn:second"/></Declaration></Ontology>"#);
    let bytes = Cell::new(0);
    let axioms = Cell::new(0);
    let triples = Cell::new(0);
    let cfg = config();
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    let mut operation = pin!(read(
        Measured {
            bytes: &xml,
            count: &bytes
        },
        &cfg,
        async |event| {
            if let OntologyEvent::Axiom(axiom) = event {
                axioms.set(axioms.get() + 1);
                let mut destination = StalledDestination { triples: &triples };
                emit_axiom(
                    &axiom,
                    iri("urn:test:stalled"),
                    &limits,
                    &cancellation,
                    &mut destination,
                )
                .await
                .unwrap();
            }
            Ok::<_, Infallible>(())
        }
    ));
    for _ in 0..3 {
        assert!(
            operation
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        assert_eq!(axioms.get(), 1);
        assert_eq!(triples.get(), 1);
        assert!(bytes.get() <= 8192);
    }
}

#[tokio::test]
async fn rejected_rdf_destination_terminates_xml_ingestion() {
    let xml = br#"<Ontology xmlns="http://www.w3.org/2002/07/owl#"><Declaration><Class IRI="urn:first"/></Declaration><Declaration><Class IRI="urn:second"/></Declaration></Ontology>"#;
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    let mut accepted = 0;
    let result = read(xml.as_slice(), &config(), async |event| {
        if let OntologyEvent::Axiom(axiom) = event {
            accepted += 1;
            emit_axiom(
                &axiom,
                iri("urn:test:reject"),
                &limits,
                &cancellation,
                &mut RejectedDestination,
            )
            .await?;
        }
        Ok::<_, owl_rdf_mapping::ReadError<&'static str>>(())
    })
    .await;
    assert!(matches!(
        result,
        Err(Ingestion::Sink(owl_rdf_mapping::ReadError::Access(
            "destination unavailable"
        )))
    ));
    assert_eq!(accepted, 1);
}

#[tokio::test]
async fn chunked_xml_preserves_partial_progress_on_a_late_error() {
    use tokio::io::AsyncWriteExt;
    let (mut source, input) = tokio::io::duplex(1);
    let writer = async move {
        let document = br#"<Ontology xmlns="http://www.w3.org/2002/07/owl#"><Declaration><Class IRI="urn:first"/></Declaration><Unsupported/></Ontology>"#;
        for byte in document {
            if source.write_all(&[*byte]).await.is_err() {
                break;
            }
        }
    };
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    let mut accepted = Vec::new();
    let ingestion = async {
        read(input, &config(), async |event| {
            if let OntologyEvent::Axiom(axiom) = event {
                let mapped = map_axiom(&axiom, iri("urn:test:chunked"), &limits, &cancellation)
                    .await
                    .unwrap();
                accepted.extend(mapped.triples);
            }
            Ok::<_, Infallible>(())
        })
        .await
    };
    let (_, result) = tokio::join!(writer, ingestion);
    assert!(matches!(
        result,
        Err(Ingestion::Codec(
            owl_xml_codec::Error::UnsupportedElement { .. }
        ))
    ));
    assert_eq!(accepted.len(), 1);
    assert_eq!(accepted[0].subject(), &Subject::Iri(iri("urn:first")));
    // Successful writes before failure are observable. Atomic import requires a transactional sink.
}

#[tokio::test]
async fn cancelled_mapping_propagates_as_a_typed_consumer_error() {
    let xml = br#"<Ontology xmlns="http://www.w3.org/2002/07/owl#"><Declaration><Class IRI="urn:first"/></Declaration><Declaration><Class IRI="urn:second"/></Declaration></Ontology>"#;
    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    cancellation.cancel();
    let mut axioms = 0;
    let result = read(xml.as_slice(), &config(), async |event| {
        if let OntologyEvent::Axiom(axiom) = event {
            axioms += 1;
            map_axiom(&axiom, iri("urn:test:cancelled"), &limits, &cancellation).await?;
        }
        Ok::<_, owl_rdf_mapping::MappingError>(())
    })
    .await;
    assert!(matches!(
        result,
        Err(Ingestion::Sink(owl_rdf_mapping::MappingError::Cancelled))
    ));
    assert_eq!(axioms, 1);
}

struct StalledDestination<'a> {
    triples: &'a Cell<usize>,
}
impl TripleSink for StalledDestination<'_> {
    type Error = Infallible;
    async fn emit(&mut self, _triple: Triple) -> Result<(), Self::Error> {
        self.triples.set(self.triples.get() + 1);
        pending().await
    }
}
struct RejectedDestination;
impl TripleSink for RejectedDestination {
    type Error = &'static str;
    async fn emit(&mut self, _triple: Triple) -> Result<(), Self::Error> {
        Err("destination unavailable")
    }
}

/// A `Send + Sync` stand-in for `std::cell::Cell`: the mapper's futures are `Send`.
#[derive(Debug, Default)]
struct Cell<T>(std::sync::Mutex<T>);
#[allow(dead_code)]
impl<T: Copy> Cell<T> {
    fn new(value: T) -> Self {
        Self(std::sync::Mutex::new(value))
    }
    fn get(&self) -> T {
        *self.0.lock().unwrap()
    }
    fn set(&self, value: T) {
        *self.0.lock().unwrap() = value;
    }
}
