//! A real OWL/XML document crosses both codec directions and the RDF mapper.
use iri_rfc3987::Iri;
use owl_rdf_mapping::{
    CancellationToken, Limits, Pattern, RdfRead, TripleCursor, map_axiom, read_axiom,
};
use owl_structural_model::{AnnotationValue, Axiom};
use owl_xml_codec::{Config, OntologyEvent, OwlXmlWriter, WriteLimits, read};
use rdf_structural_model::{LiteralFacets, Subject, Term, Triple};
use std::{convert::Infallible, num::NonZeroUsize};

fn iri(value: &str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).unwrap()
}
fn nonzero(value: usize) -> NonZeroUsize {
    NonZeroUsize::new(value).unwrap()
}
fn config() -> Config {
    Config::new(iri("urn:document-base:"), nonzero(16384))
}

// This small fixture is explicitly capped. Production backends supply their own
// lazy, graph-scoped cursor and bound I/O instead of collecting an ontology.
struct Graph(Vec<Triple>);
impl Graph {
    fn insert(&mut self, row: Triple) {
        if !self.0.contains(&row) {
            assert!(self.0.len() < 128, "fixture graph exceeds its declared cap");
            self.0.push(row);
        }
    }
}
struct Cursor<'a> {
    rows: &'a [Triple],
    pattern: Pattern,
    offset: usize,
    term_limit: usize,
}
fn subject_size(subject: &Subject) -> usize {
    match subject {
        Subject::Iri(value) => value.as_str().len(),
        Subject::BlankNode(value) => value.scope().as_str().len() + value.label().len(),
        Subject::Extension(value) => match *value {},
    }
}
fn object_size(object: &Term) -> usize {
    match object {
        Term::Iri(value) => value.as_str().len(),
        Term::BlankNode(value) => value.scope().as_str().len() + value.label().len(),
        Term::Literal(value) => {
            let facets = match value.metadata().facets() {
                LiteralFacets::None => 0,
                LiteralFacets::Language(tag) => tag.as_str().len(),
                LiteralFacets::Directional { language, .. } => language.as_str().len() + 3,
            };
            value.lexical().len() + value.metadata().datatype().as_str().len() + facets
        }
        Term::Triple(_) => panic!("fixture contains unsupported RDF triple term"),
        Term::Extension(value) => match *value {},
    }
}
impl TripleCursor for Cursor<'_> {
    type Error = &'static str;
    async fn next(&mut self) -> Result<Option<Triple>, Self::Error> {
        while let Some(row) = self.rows.get(self.offset) {
            self.offset += 1;
            if !self.pattern.matches(row) {
                continue;
            }
            if [
                subject_size(row.subject()),
                row.predicate().as_str().len(),
                object_size(row.object()),
            ]
            .iter()
            .any(|size| *size > self.term_limit)
            {
                return Err("fixture backend term bound");
            }
            return Ok(Some(row.clone()));
        }
        Ok(None)
    }
}
impl RdfRead for Graph {
    type Error = &'static str;
    type Cursor<'a> = Cursor<'a>;
    async fn query(
        &self,
        pattern: Pattern,
        max_term_bytes: usize,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        Ok(Cursor {
            rows: &self.0,
            pattern,
            offset: 0,
            term_limit: max_term_bytes,
        })
    }
}

const DOCUMENT: &[u8] = br#"<Ontology xmlns="http://www.w3.org/2002/07/owl#" ontologyIRI="urn:roundtrip" versionIRI="urn:roundtrip:v1">
 <Declaration><Class IRI="urn:A"/></Declaration>
 <Declaration><Class IRI="urn:B"/></Declaration>
 <Declaration><ObjectProperty IRI="urn:p"/></Declaration>
 <Declaration><ObjectProperty IRI="urn:q"/></Declaration>
 <Declaration><ObjectProperty IRI="urn:out"/></Declaration>
 <Declaration><AnnotationProperty IRI="urn:note"/></Declaration>
 <Declaration><AnnotationProperty IRI="urn:author"/></Declaration>
 <Declaration><NamedIndividual IRI="urn:i"/></Declaration>
 <SubClassOf>
  <Annotation>
   <Annotation><AnnotationProperty IRI="urn:author"/><IRI>urn:source</IRI></Annotation>
   <AnnotationProperty IRI="urn:note"/><Literal xml:lang="en">bounded &amp; exact</Literal>
  </Annotation>
  <Class IRI="urn:A"/>
  <ObjectSomeValuesFrom><ObjectInverseOf><ObjectProperty IRI="urn:p"/></ObjectInverseOf>
   <ObjectAllValuesFrom><ObjectProperty IRI="urn:q"/><Class IRI="urn:B"/></ObjectAllValuesFrom>
  </ObjectSomeValuesFrom>
 </SubClassOf>
 <SubClassOf><Class IRI="urn:A"/><ObjectHasValue><ObjectProperty IRI="urn:p"/><NamedIndividual IRI="urn:i"/></ObjectHasValue></SubClassOf>
 <SubClassOf><Class IRI="urn:B"/><ObjectHasSelf><ObjectInverseOf><ObjectProperty IRI="urn:q"/></ObjectInverseOf></ObjectHasSelf></SubClassOf>
 <SubObjectPropertyOf><ObjectPropertyChain><ObjectProperty IRI="urn:p"/><ObjectProperty IRI="urn:q"/><ObjectProperty IRI="urn:p"/></ObjectPropertyChain><ObjectProperty IRI="urn:out"/></SubObjectPropertyOf>
</Ontology>"#;

#[tokio::test]
async fn document_model_rdf_model_and_xml_preserve_restrictions_annotations_and_chains() {
    let mut events = Vec::new();
    read(DOCUMENT, &config(), async |event| {
        events.push(event);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    let axioms: Vec<&Axiom> = events
        .iter()
        .filter_map(|event| match event {
            OntologyEvent::Axiom(axiom) => Some(axiom.as_ref()),
            _ => None,
        })
        .collect();
    assert_eq!(axioms.len(), 12);
    let note = &axioms[8].annotations().as_slice()[0];
    assert_eq!(note.property(), &iri("urn:note"));
    assert_eq!(note.annotations().as_slice().len(), 1);
    let AnnotationValue::Literal(value) = note.value() else {
        panic!("source language literal lost");
    };
    assert_eq!(value.lexical(), "bounded & exact");
    assert!(
        matches!(value.metadata().facets(), LiteralFacets::Language(tag) if tag.as_str() == "en")
    );

    let limits = Limits::default();
    let cancellation = CancellationToken::default();
    let mut graph = Graph(Vec::new());
    let mut roots = Vec::new();
    for (occurrence, axiom) in axioms.iter().enumerate() {
        let mapped = map_axiom(
            axiom,
            iri(&format!("urn:roundtrip:occurrence:{occurrence}")),
            &limits,
            &cancellation,
        )
        .unwrap();
        roots.push(mapped.root);
        for triple in mapped.triples {
            graph.insert(triple);
        }
    }
    let mut recovered = Vec::new();
    for (root, original) in roots.iter().zip(&axioms) {
        let axiom = read_axiom(root, &graph, &limits, &cancellation)
            .await
            .unwrap();
        assert_eq!(&axiom, *original);
        recovered.push(axiom);
    }
    let mut writer = OwlXmlWriter::new(
        Vec::new(),
        WriteLimits {
            event_bytes: nonzero(8192),
            prefixes: 8,
        },
    );
    let mut recovered = recovered.into_iter();
    for event in events {
        let event = match event {
            OntologyEvent::Axiom(_) => OntologyEvent::Axiom(Box::new(recovered.next().unwrap())),
            metadata => metadata,
        };
        writer.write_event(&event).await.unwrap();
    }
    assert!(recovered.next().is_none());
    writer.finish().await.unwrap();
    let xml = writer.into_inner();
    let mut reparsed = Vec::new();
    let mut reparsed_metadata = Vec::new();
    read(xml.as_slice(), &config(), async |event| {
        match event {
            OntologyEvent::Axiom(axiom) => reparsed.push(*axiom),
            metadata => reparsed_metadata.push(metadata),
        }
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(
        reparsed_metadata,
        vec![OntologyEvent::Ontology(
            owl_structural_model::OntologyId::versioned(
                iri("urn:roundtrip"),
                iri("urn:roundtrip:v1")
            )
        )]
    );
    let mut decoded_again = Vec::new();
    for root in &roots {
        decoded_again.push(
            read_axiom(root, &graph, &limits, &cancellation)
                .await
                .unwrap(),
        );
    }
    assert_eq!(reparsed, decoded_again);
}
