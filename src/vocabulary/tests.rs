use owl_structural_model::EntityKind;
use rdf_structural_model::{Subject, Term, Triple};

use super::VocabularyTable;
use crate::encode::{OWL, RDF, RDFS, iri};

fn declaration(local: &str, ns: &str, kind: &str) -> Triple {
    Triple::new(
        Subject::Iri(iri("http://example.org/", local)),
        iri(RDF, "type"),
        Term::Iri(iri(ns, kind)),
    )
}

#[tokio::test]
async fn collects_declarations_merges_and_round_trips() {
    let mut first = VocabularyTable::new();
    first.observe(&declaration("p", OWL, "ObjectProperty"));
    first.observe(&declaration("C", OWL, "Class"));
    first.observe(&declaration("x", "http://example.org/", "Thing"));
    let mut second = VocabularyTable::new();
    second.observe(&declaration("C", RDFS, "Datatype"));
    first.merge(second);
    assert_eq!(first.len(), 2, "non-declaration typing is not retained");
    let both = first.kinds(&iri("http://example.org/", "C"));
    assert!(both.contains(EntityKind::Class) && both.contains(EntityKind::Datatype));

    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("table.decl");
    first.store(&path).await.expect("store");
    assert_eq!(VocabularyTable::load(&path).await.expect("load"), first);
    async_fs_io::write_bytes(&path, b"garbage!")
        .await
        .expect("write");
    assert!(VocabularyTable::load(&path).await.is_err());
}
