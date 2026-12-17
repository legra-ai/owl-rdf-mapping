//! The bridge from oxrdf's parsed triples to the RDF model of this crate.

use iri_rfc3987::Iri;
use rdf_structural_model::{BlankNodeId, Literal, Subject, Term, Triple};

/// The scope of every blank node in the parsed document.
pub fn document_scope() -> Iri<String> {
    Iri::parse_owned("urn:bench:document".to_owned()).expect("valid scope IRI")
}

fn iri(node: &oxrdf::NamedNode) -> Iri<String> {
    Iri::parse_owned(node.as_str().to_owned()).expect("parsed IRIs are valid")
}

fn blank(node: &oxrdf::BlankNode, scope: &Iri<String>) -> BlankNodeId {
    BlankNodeId::try_new(scope.clone(), node.as_str().to_owned()).expect("valid blank label")
}

/// One parsed triple in this crate's model; the corpus has no language tags.
pub fn triple(parsed: &oxrdf::Triple, scope: &Iri<String>) -> Triple {
    let subject = match &parsed.subject {
        oxrdf::NamedOrBlankNode::NamedNode(node) => Subject::Iri(iri(node)),
        oxrdf::NamedOrBlankNode::BlankNode(node) => Subject::BlankNode(blank(node, scope)),
    };
    let object = match &parsed.object {
        oxrdf::Term::NamedNode(node) => Term::Iri(iri(node)),
        oxrdf::Term::BlankNode(node) => Term::BlankNode(blank(node, scope)),
        oxrdf::Term::Literal(literal) => Term::Literal(
            Literal::typed(literal.value(), iri(&literal.datatype().into_owned()))
                .expect("valid typed literal"),
        ),
        #[allow(unreachable_patterns)]
        _ => unreachable!("the corpus has no triple terms"),
    };
    Triple::new(subject, iri(&parsed.predicate), object)
}
