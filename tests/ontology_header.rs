use std::cell::Cell;

use iri_rfc3987::Iri;
use owl_rdf_mapping::{HeaderMapError, map_ontology_header};
use owl_structural_model::OntologyId;
use rdf_structural_model::{BlankNodeId, Subject, Term, Triple};

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const OWL_ONTOLOGY: &str = "http://www.w3.org/2002/07/owl#Ontology";
const OWL_VERSION: &str = "http://www.w3.org/2002/07/owl#versionIRI";
const OWL_IMPORTS: &str = "http://www.w3.org/2002/07/owl#imports";

fn iri(input: &str) -> Iri<String> {
    Iri::parse_owned(input.to_owned()).unwrap()
}

fn triple(subject: &Subject, predicate: &str, object: &str) -> Triple {
    Triple::new(subject.clone(), iri(predicate), Term::Iri(iri(object)))
}

#[test]
fn versioned_header_maps_the_ontology_identity_and_each_import_on_demand() {
    // OWL 2 Mapping to RDF Graphs, Second Edition, Table 1, named Ontology row.
    let id = OntologyId::versioned(iri("urn:ontology"), iri("urn:version"));
    let subject = Subject::Iri(iri("urn:ontology"));
    let pulls = Cell::new(0);
    let imports = std::iter::from_fn(|| {
        let current = pulls.get();
        pulls.set(current + 1);
        match current {
            0 => Some(iri("urn:import:one")),
            1 => Some(iri("urn:import:two")),
            2 => None,
            _ => panic!("an exhausted source must not be pulled again"),
        }
    });

    let mut output = map_ontology_header(&id, None, imports).unwrap();
    assert_eq!(pulls.get(), 0);
    assert_eq!(
        output.next(),
        Some(triple(&subject, RDF_TYPE, OWL_ONTOLOGY))
    );
    assert_eq!(
        output.next(),
        Some(triple(&subject, OWL_VERSION, "urn:version"))
    );
    assert_eq!(pulls.get(), 0);
    assert_eq!(
        output.next(),
        Some(triple(&subject, OWL_IMPORTS, "urn:import:one"))
    );
    assert_eq!(pulls.get(), 1);
    assert_eq!(
        output.next(),
        Some(triple(&subject, OWL_IMPORTS, "urn:import:two"))
    );
    assert_eq!(pulls.get(), 2);
    assert!(output.next().is_none());
    assert!(output.next().is_none());
    assert_eq!(pulls.get(), 3);
}

#[test]
fn maps_named_and_anonymous_unversioned_headers() {
    // Both Ontology rows permit zero imports and omit a missing version.
    let named = OntologyId::named(iri("urn:ontology"));
    let output: Vec<_> = map_ontology_header(&named, None, []).unwrap().collect();
    let subject = Subject::Iri(iri("urn:ontology"));
    assert_eq!(output, [triple(&subject, RDF_TYPE, OWL_ONTOLOGY)]);

    let anonymous = OntologyId::anonymous();
    let blank = BlankNodeId::try_new(iri("urn:document-scope"), "ontology".to_owned()).unwrap();
    let output: Vec<_> = map_ontology_header(&anonymous, Some(&blank), [iri("urn:import")])
        .unwrap()
        .collect();
    let subject = Subject::BlankNode(blank);
    assert_eq!(
        output,
        [
            triple(&subject, RDF_TYPE, OWL_ONTOLOGY),
            triple(&subject, OWL_IMPORTS, "urn:import"),
        ]
    );
}

#[test]
fn rejects_mismatched_blank_identity_before_processing_imports() {
    let blank = BlankNodeId::try_new(iri("urn:document-scope"), "ontology".to_owned()).unwrap();
    let imports = || std::iter::from_fn(|| panic!("the header's identity was not validated"));
    let named = OntologyId::named(iri("urn:ontology"));
    let anonymous = OntologyId::anonymous();
    assert!(matches!(
        map_ontology_header(&named, Some(&blank), imports()),
        Err(HeaderMapError::UnexpectedBlankNode)
    ));
    assert!(matches!(
        map_ontology_header(&anonymous, None, imports()),
        Err(HeaderMapError::MissingBlankNode)
    ));
}
