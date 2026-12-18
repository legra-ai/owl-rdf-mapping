//! A real OWL/XML document crosses both codec directions and the RDF mapper.
use iri_rfc3987::Iri;
mod support;
use owl_rdf_mapping::{
    CancellationToken, Limits, MappingError, OwnedPattern, Pattern, RdfRead, ReadError, Row,
    TripleCursor, read_axiom,
};
use owl_structural_model::{AnnotationValue, Axiom};
use owl_xml_codec::{Config, OntologyEvent, OwlXmlWriter, WriteLimits};
use rdf_structural_model::{LiteralFacets, Subject, Term, Triple};
use std::{collections::BTreeMap, convert::Infallible, num::NonZeroUsize};
use support::{map_axiom, read};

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
    pattern: OwnedPattern,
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
impl<'a> TripleCursor<'a> for Cursor<'a> {
    type Error = &'static str;
    async fn next(&mut self) -> Result<Option<Row<'a>>, Self::Error> {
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
            return Ok(Some(Row::of(row)));
        }
        Ok(None)
    }
}
impl RdfRead for Graph {
    type Error = &'static str;
    type Cursor<'a> = Cursor<'a>;
    async fn query(
        &self,
        pattern: Pattern<'_>,
        max_term_bytes: usize,
    ) -> Result<Self::Cursor<'_>, Self::Error> {
        Ok(Cursor {
            rows: &self.0,
            pattern: pattern.owned(),
            offset: 0,
            term_limit: max_term_bytes,
        })
    }
}

const DOCUMENT: &[u8] = br#"<Ontology xmlns="http://www.w3.org/2002/07/owl#" ontologyIRI="urn:roundtrip" versionIRI="urn:roundtrip:v1">
 <Annotation><AnnotationProperty IRI="urn:note"/><IRI>urn:ontology-note</IRI></Annotation>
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
 <Declaration><DataProperty IRI="urn:code"/></Declaration>
 <HasKey>
  <Annotation><AnnotationProperty IRI="urn:author"/><IRI>urn:key-source</IRI></Annotation>
  <Class IRI="urn:A"/>
  <ObjectInverseOf><ObjectProperty IRI="urn:p"/></ObjectInverseOf>
  <DataProperty IRI="urn:code"/>
 </HasKey>
 <AnnotationAssertion>
  <Annotation><AnnotationProperty IRI="urn:author"/><IRI>urn:assertion-source</IRI></Annotation>
  <AnnotationProperty IRI="urn:note"/><IRI>urn:A</IRI><Literal xml:lang="en">name</Literal>
 </AnnotationAssertion>
</Ontology>"#;

#[tokio::test]
async fn document_round_trip_preserves_restrictions_annotations_chains_and_keys() {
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
    assert_eq!(axioms.len(), 15);
    assert!(matches!(axioms[13], Axiom::HasKey { .. }));
    assert!(matches!(axioms[14], Axiom::AnnotationAssertion { .. }));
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
        .await
        .unwrap();
        roots.push(mapped.root);
        for triple in mapped.triples {
            graph.insert(triple);
        }
    }
    // The foreign graph contains the same main triple with a conflicting kind.
    // Only the selected graph may supply typing and annotation context.
    let annotation_root = roots.last().unwrap();
    let mut foreign = Graph(vec![annotation_root.clone()]);
    foreign.insert(Triple::new(
        Subject::Iri(iri("urn:note")),
        iri("http://www.w3.org/1999/02/22-rdf-syntax-ns#type"),
        Term::Iri(iri("http://www.w3.org/2002/07/owl#DatatypeProperty")),
    ));
    let graphs = BTreeMap::from([("urn:selected", graph), ("urn:foreign", foreign)]);
    let graph = &graphs["urn:selected"];
    assert!(matches!(
        read_axiom(
            annotation_root,
            &graphs["urn:foreign"],
            &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &cancellation
        )
        .await,
        Ok(Axiom::DataPropertyAssertion { .. })
    ));
    assert!(matches!(
        read_axiom(
            &roots[13],
            &graphs["urn:foreign"],
            &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &cancellation
        )
        .await,
        Err(ReadError::Mapping(MappingError::Malformed(
            "main triple missing from graph"
        )))
    ));
    let mut recovered = Vec::new();
    for (root, original) in roots.iter().zip(&axioms) {
        let axiom = read_axiom(
            root,
            graph,
            &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &cancellation,
        )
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
    let mut original_metadata = Vec::new();
    for event in events {
        match event {
            OntologyEvent::Axiom(_) => writer
                .write_event(&OntologyEvent::Axiom(Box::new(recovered.next().unwrap())))
                .await
                .unwrap(),
            metadata => {
                writer.write_event(&metadata).await.unwrap();
                original_metadata.push(metadata);
            }
        }
    }
    assert!(matches!(
        original_metadata.as_slice(),
        [OntologyEvent::Ontology(id), OntologyEvent::OntologyAnnotation(note)]
            if id == &owl_structural_model::OntologyId::versioned(
                iri("urn:roundtrip"), iri("urn:roundtrip:v1")
            ) && note.property() == &iri("urn:note")
                && note.value() == &AnnotationValue::Iri(iri("urn:ontology-note"))
    ));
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
    assert_eq!(reparsed_metadata, original_metadata);
    let mut decoded_again = Vec::new();
    for root in &roots {
        decoded_again.push(
            read_axiom(
                root,
                graph,
                &owl_rdf_mapping::DocumentDeclarations,
                &limits,
                &cancellation,
            )
            .await
            .unwrap(),
        );
    }
    assert_eq!(reparsed, decoded_again);
}

#[tokio::test]
async fn negative_assertions_round_trip_from_owl_xml_through_selected_rdf_graph() {
    let xml = br#"<Ontology xmlns="http://www.w3.org/2002/07/owl#">
      <NegativeObjectPropertyAssertion>
        <ObjectProperty IRI="urn:p"/>
        <NamedIndividual IRI="urn:i"/>
        <NamedIndividual IRI="urn:j"/>
      </NegativeObjectPropertyAssertion>
    </Ontology>"#;
    let mut count = 0;
    read(xml.as_slice(), &config(), async |event| {
        if let OntologyEvent::Axiom(axiom) = event {
            assert!(matches!(
                *axiom,
                Axiom::NegativeObjectPropertyAssertion { .. }
            ));
            let limits = Limits::default();
            let cancel = CancellationToken::default();
            let mapped = map_axiom(&axiom, iri("urn:negative"), &limits, &cancel)
                .await
                .unwrap();
            let mut graph = Graph(mapped.triples);
            let typed = Triple::new(
                Subject::Iri(iri("urn:p")),
                iri("http://www.w3.org/1999/02/22-rdf-syntax-ns#type"),
                Term::Iri(iri("http://www.w3.org/2002/07/owl#ObjectProperty")),
            );
            assert!(matches!(
                read_axiom(
                    &mapped.root,
                    &graph,
                    &owl_rdf_mapping::DocumentDeclarations,
                    &limits,
                    &cancel
                )
                .await,
                Err(ReadError::Mapping(MappingError::PropertyTyping { .. }))
            ));
            graph.insert(typed);
            assert_eq!(
                read_axiom(
                    &mapped.root,
                    &graph,
                    &owl_rdf_mapping::DocumentDeclarations,
                    &limits,
                    &cancel
                )
                .await
                .unwrap(),
                *axiom
            );
            count += 1;
        }
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn shared_anonymous_individual_survives_xml_to_rdf_and_back() {
    let xml = br#"<Ontology xmlns="http://www.w3.org/2002/07/owl#">
      <Declaration><Class IRI="urn:C"/></Declaration>
      <Declaration><ObjectProperty IRI="urn:p"/></Declaration>
      <ClassAssertion>
        <ObjectIntersectionOf><Class IRI="urn:C"/><ObjectOneOf><AnonymousIndividual nodeID="x"/></ObjectOneOf></ObjectIntersectionOf>
        <AnonymousIndividual nodeID="x"/>
      </ClassAssertion>
      <ObjectPropertyAssertion><ObjectProperty IRI="urn:p"/><AnonymousIndividual nodeID="x"/><AnonymousIndividual nodeID="x"/></ObjectPropertyAssertion>
    </Ontology>"#;
    let mut roots = Vec::new();
    let mut graph = Graph(Vec::new());
    let mut parsed = Vec::new();
    let limits = Limits::default();
    let cancel = CancellationToken::default();
    read(
        xml.as_slice(),
        &config().with_blank_node_scope(iri("urn:input")),
        async |event| {
            if let OntologyEvent::Axiom(axiom) = event {
                let mapped = map_axiom(
                    &axiom,
                    iri(&format!("urn:map:{}", roots.len())),
                    &limits,
                    &cancel,
                )
                .await
                .unwrap();
                roots.push(mapped.root);
                for row in mapped.triples {
                    graph.insert(row);
                }
                parsed.push(*axiom);
            }
            Ok::<_, Infallible>(())
        },
    )
    .await
    .unwrap();
    assert_eq!(roots.len(), 4);
    assert!(
        matches!(roots[2].subject(), Subject::BlankNode(id) if id.scope() == &iri("urn:input") && id.label() == "x")
    );
    assert_eq!(roots[2].subject(), roots[3].subject());
    for (root, axiom) in roots.iter().zip(parsed) {
        assert_eq!(
            read_axiom(
                root,
                &graph,
                &owl_rdf_mapping::DocumentDeclarations,
                &limits,
                &cancel
            )
            .await
            .unwrap(),
            axiom
        );
    }
}

#[tokio::test]
async fn data_restrictions_preserve_lexical_literals_and_datatypes_through_rdf() {
    let xml = br#"<Ontology xmlns="http://www.w3.org/2002/07/owl#">
      <Declaration><DataProperty IRI="urn:code"/></Declaration>
      <Declaration><Datatype IRI="urn:code-range"/></Declaration>
      <DatatypeDefinition>
        <Annotation><AnnotationProperty IRI="urn:note"/><Literal>range</Literal></Annotation>
        <Datatype IRI="urn:code-range"/>
        <DataOneOf><Literal datatypeIRI="http://www.w3.org/2001/XMLSchema#integer">001</Literal></DataOneOf>
      </DatatypeDefinition>
      <SubClassOf><Class IRI="urn:C"/><DataHasValue><DataProperty IRI="urn:code"/>
        <Literal datatypeIRI="http://www.w3.org/2001/XMLSchema#integer">001</Literal>
      </DataHasValue></SubClassOf>
      <SubClassOf><Class IRI="urn:C"/><DataSomeValuesFrom><DataProperty IRI="urn:code"/>
        <DataIntersectionOf>
          <Datatype IRI="http://www.w3.org/2001/XMLSchema#integer"/>
          <DataComplementOf><DataOneOf>
            <Literal datatypeIRI="http://www.w3.org/2001/XMLSchema#integer">000</Literal>
          </DataOneOf></DataComplementOf>
        </DataIntersectionOf>
      </DataSomeValuesFrom></SubClassOf>
    </Ontology>"#;
    let mut roots = Vec::new();
    let mut graph = Graph(Vec::new());
    let mut expected = Vec::new();
    let limits = Limits::default();
    let cancel = CancellationToken::default();
    read(xml.as_slice(), &config(), async |event| {
        if let OntologyEvent::Axiom(axiom) = event {
            let mapped = map_axiom(
                &axiom,
                iri(&format!("urn:map:{}", roots.len())),
                &limits,
                &cancel,
            )
            .await
            .unwrap();
            roots.push(mapped.root);
            for row in mapped.triples {
                graph.insert(row);
            }
            expected.push(*axiom);
        }
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(roots.len(), 5);
    assert!(graph.0.iter().any(|row| row.predicate().as_str()
        == "http://www.w3.org/2002/07/owl#hasValue"
        && matches!(row.object(), Term::Literal(value) if value.lexical() == "001")));
    for (root, axiom) in roots.iter().zip(expected) {
        assert_eq!(
            read_axiom(
                root,
                &graph,
                &owl_rdf_mapping::DocumentDeclarations,
                &limits,
                &cancel
            )
            .await
            .unwrap(),
            axiom
        );
    }
}
