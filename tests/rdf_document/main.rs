//! `RdfDocument` behind a format for RDF/XML, and on its own.

mod pulling;
mod rdf_xml;

use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use futures_util::{Stream, StreamExt, stream};
use iri_rfc3987::Iri;
use owl_rdf_mapping::{
    Limits, MappingRefusals, RdfDocument, RdfFormat, RefusalKind, RefusalObserver, RefusalTally,
    RefusedStatement,
};
use owl_structural_model::{
    AxiomKind, DeclarationContext, DeclarationFacts, DocumentItem, DocumentLocation,
    DocumentSyntax, Entity, EntityKind, FormatError, FormatErrorKind, FormatInput, ImportIri,
    NoDeclarations, OntologyFormat, OntologyId,
};
use rdf_structural_model::{Literal, Subject, Term, Triple};
use rdf_xml::{RdfXmlTriples, WithNamedGraphs};

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
const OWL: &str = "http://www.w3.org/2002/07/owl#";
const SHOP: &str = "https://example.com/shop";

/// An ontology with an import, a label and a class whose restriction uses a
/// property that the document does not declare.
const DOCUMENT: &str = r##"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
    xmlns:rdfs="http://www.w3.org/2000/01/rdf-schema#" xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="https://example.com/shop">
    <owl:versionIRI rdf:resource="https://example.com/shop/1"/>
    <owl:imports rdf:resource="https://example.com/sales"/>
    <rdfs:label>Shop</rdfs:label>
  </owl:Ontology>
  <owl:Class rdf:about="https://example.com/Order"/>
  <owl:Class rdf:about="https://example.com/Customer">
    <rdfs:subClassOf>
      <owl:Restriction>
        <owl:onProperty rdf:resource="https://example.com/places"/>
        <owl:someValuesFrom rdf:resource="https://example.com/Order"/>
      </owl:Restriction>
    </rdfs:subClassOf>
  </owl:Class>
</rdf:RDF>
"##;

/// Room for a small axiom.
const SMALL: Limits = Limits {
    depth: 8,
    axiom_bytes: NonZeroUsize::new(256 << 10).unwrap(),
};

fn iri(value: &str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).unwrap()
}

fn shop() -> DocumentLocation {
    DocumentLocation::new(iri("https://example.com/shop.rdf"))
}

fn held(text: &str) -> Arc<[u8]> {
    text.as_bytes().into()
}

/// The declarations of the import.
fn sales() -> DeclarationFacts {
    [&Entity::new(
        EntityKind::ObjectProperty,
        iri("https://example.com/places"),
    )]
    .into_iter()
    .collect()
}

async fn items<D: DeclarationContext + 'static>(
    refusals: MappingRefusals,
    imports: D,
) -> Vec<Result<DocumentItem, FormatError>> {
    let location = shop();
    let input = FormatInput::new(held(DOCUMENT), &location, DocumentSyntax::RdfXml);
    let opened = RdfFormat::new(RdfXmlTriples)
        .with_refusals(refusals)
        .open(input, imports)
        .await
        .unwrap();
    opened.split().1.collect().await
}

fn kinds(items: &[Result<DocumentItem, FormatError>]) -> Vec<Option<AxiomKind>> {
    items
        .iter()
        .map(|item| match item.as_ref().unwrap() {
            DocumentItem::Axiom(axiom) => Some(axiom.kind()),
            _ => None,
        })
        .collect()
}

fn triple(subject: &str, predicate: &str, object: &str) -> Triple {
    Triple::new(
        Subject::Iri(iri(subject)),
        iri(predicate),
        Term::Iri(iri(object)),
    )
}

fn typed(subject: &str, class: &str) -> Triple {
    triple(subject, &format!("{RDF}type"), &format!("{OWL}{class}"))
}

/// The triples as a codec gives them, counting how many were asked for.
fn counted(
    triples: Vec<Triple>,
    asked: &AtomicUsize,
) -> impl Stream<Item = Result<Triple, FormatError>> + Send {
    stream::iter(triples).map(|triple| {
        asked.fetch_add(1, Ordering::Relaxed);
        Ok(triple)
    })
}

async fn read(triples: Vec<Triple>) -> Result<RdfDocument, FormatError> {
    RdfDocument::read(counted(triples, &AtomicUsize::new(0)), &shop()).await
}

#[tokio::test]
async fn an_import_declares_the_property_of_a_restriction() {
    let mut found = kinds(&items(MappingRefusals::Fail, sales()).await);
    found.sort_by_key(|kind| format!("{kind:?}"));
    assert_eq!(
        found,
        [
            None,
            Some(AxiomKind::Declaration),
            Some(AxiomKind::Declaration),
            Some(AxiomKind::SubClassOf)
        ]
    );
}

#[tokio::test]
async fn the_header_the_summary_and_the_name_agree() {
    let (location, format) = (shop(), RdfFormat::new(RdfXmlTriples));
    let input = || FormatInput::new(held(DOCUMENT), &location, DocumentSyntax::RdfXml);
    let id = OntologyId::versioned(iri(SHOP), iri("https://example.com/shop/1"));

    let opened = format.open(input(), NoDeclarations).await.unwrap();
    assert_eq!(opened.header().id(), &id);
    let imports: Vec<_> = opened.header().imports().map(ImportIri::iri).collect();
    assert_eq!(imports, [&iri("https://example.com/sales")]);

    let summary = format.summarize(input()).await.unwrap();
    assert_eq!(summary.header(), opened.header());
    assert_eq!(summary.declarations().len(), 2);
    assert_eq!(format.name(input()).await.unwrap(), Some(id));

    let order = iri("https://example.com/Order");
    let kinds = format.declared_kinds(input(), &order).await.unwrap();
    assert_eq!(kinds.iter().collect::<Vec<_>>(), [EntityKind::Class]);
}

#[tokio::test]
async fn a_refused_statement_ends_the_stream_by_default() {
    let items = items(MappingRefusals::default(), NoDeclarations).await;
    let error = items.last().unwrap().as_ref().unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::Refused);
    assert!(
        error.to_string().contains("https://example.com/places"),
        "{error}"
    );
    assert_eq!(items.iter().filter(|item| item.is_err()).count(), 1);
}

#[tokio::test]
async fn refused_statements_can_be_counted_or_observed() {
    /// Keeps what a report about a refusal needs.
    #[derive(Debug, Default)]
    struct Report(Mutex<Vec<(DocumentLocation, RefusalKind, Option<String>)>>);
    impl RefusalObserver for Report {
        fn refused(&self, refusal: RefusedStatement<'_>) {
            self.0.lock().unwrap().push((
                refusal.location().clone(),
                refusal.kind(),
                refusal.undeclared().map(str::to_owned),
            ));
        }
    }

    let tally = RefusalTally::default();
    let counted = items(MappingRefusals::Skip(tally.clone()), NoDeclarations).await;
    assert_eq!(kinds(&counted).len(), 3);

    let report = Arc::new(Report::default());
    let observed = items(MappingRefusals::Observe(report.clone()), NoDeclarations).await;
    assert_eq!(kinds(&observed), kinds(&counted));

    let report = report.0.lock().unwrap();
    assert_eq!(tally.total(), report.len() as u64);
    assert!(report.contains(&(
        shop(),
        RefusalKind::PropertyDeclaration,
        Some("https://example.com/places".to_owned())
    )));
}

#[tokio::test]
async fn a_document_needs_exactly_one_ontology() {
    let absent = read(vec![typed("ex:A", "Class")]).await.unwrap_err();
    let several = read(vec![typed("ex:a", "Ontology"), typed("ex:b", "Ontology")]);
    for error in [absent, several.await.unwrap_err()] {
        assert_eq!(error.kind(), FormatErrorKind::Header, "{error}");
    }
}

/// Data that uses a class of another file: its first statement would be
/// refused, but what is wrong is that no ontology is there.
#[tokio::test]
async fn data_without_an_ontology_says_so() {
    let data = vec![triple(
        "https://example.com/order-1",
        &format!("{RDF}type"),
        "https://example.com/Order",
    )];
    let error = read(data).await.unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::Header, "{error}");
    assert!(error.to_string().contains("owl:Ontology"), "{error}");
}

#[tokio::test]
async fn the_name_takes_no_more_triples_than_needed() {
    let triples = vec![
        typed(SHOP, "Ontology"),
        typed("ex:A", "Class"),
        typed("ex:B", "Class"),
        typed("ex:C", "Class"),
    ];
    let asked = AtomicUsize::new(0);
    let name = RdfDocument::name(counted(triples, &asked)).await.unwrap();
    assert_eq!(name, Some(OntologyId::named(iri(SHOP))));
    assert_eq!(asked.into_inner(), 2);
}

#[tokio::test]
async fn an_error_of_the_codec_keeps_its_position() {
    let location = shop();
    let broken = DOCUMENT.replace("</owl:Ontology>", "</owl:Class>");
    let input = FormatInput::new(held(&broken), &location, DocumentSyntax::RdfXml);
    let opened = RdfFormat::new(RdfXmlTriples)
        .open(input, NoDeclarations)
        .await;
    let Err(error) = opened else {
        panic!("a tag that does not match was read");
    };
    assert_eq!(error.kind(), FormatErrorKind::Decode);
    assert_eq!(error.position().unwrap().line().get(), 7);
    assert!(error.to_string().starts_with("line 7: "), "{error}");
}

/// Reads an axiom that is valid but too large, and expects the stream to end
/// with an error that says so.
async fn ends_at_the_limit(refusals: MappingRefusals) {
    // One union with more members than there is memory for.
    let member = |index: usize| format!("<owl:Class rdf:about=\"https://example.com/C{index}\"/>");
    let members: String = (0..2000).map(member).collect();
    let document = format!(
        "<rdf:RDF xmlns:rdf=\"{RDF}\" xmlns:owl=\"{OWL}\"><owl:Ontology rdf:about=\"{SHOP}\"/>\
         <owl:Class rdf:about=\"https://example.com/A\">\
         <owl:unionOf rdf:parseType=\"Collection\">{members}</owl:unionOf></owl:Class></rdf:RDF>"
    );
    let location = shop();
    let input = FormatInput::new(held(&document), &location, DocumentSyntax::RdfXml);
    let format = RdfFormat::new(RdfXmlTriples)
        .with_refusals(refusals)
        .with_limits(SMALL);
    let opened = format.open(input, NoDeclarations).await.unwrap();
    let items = opened.split().1.collect::<Vec<_>>().await;
    let error = items.last().unwrap().as_ref().unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::Limit, "{error}");
}

#[tokio::test]
async fn an_axiom_beyond_the_limits_is_never_skipped() {
    /// An axiom that is too large is not a refusal, so nothing arrives here.
    #[derive(Debug)]
    struct Nothing;
    impl RefusalObserver for Nothing {
        fn refused(&self, refusal: RefusedStatement<'_>) {
            panic!("observed as a refusal: {}", refusal.message());
        }
    }

    ends_at_the_limit(MappingRefusals::Fail).await;
    ends_at_the_limit(MappingRefusals::Observe(Arc::new(Nothing))).await;
    let tally = RefusalTally::default();
    ends_at_the_limit(MappingRefusals::Skip(tally.clone())).await;
    assert_eq!(tally.total(), 0);
}

#[tokio::test]
async fn a_header_beyond_the_limits_is_an_error_of_that_kind() {
    // One label of the ontology with more annotations than the limits allow.
    let comment = |index: usize| format!("<rdfs:comment>{index}</rdfs:comment>");
    let comments: String = (0..5000).map(comment).collect();
    let document = format!(
        "<rdf:RDF xmlns:rdf=\"{RDF}\" xmlns:rdfs=\"{RDFS}\" xmlns:owl=\"{OWL}\">\
         <owl:Ontology rdf:about=\"{SHOP}\"><rdfs:label>Shop</rdfs:label></owl:Ontology>\
         <owl:Axiom><owl:annotatedSource rdf:resource=\"{SHOP}\"/>\
         <owl:annotatedProperty rdf:resource=\"{RDFS}label\"/>\
         <owl:annotatedTarget>Shop</owl:annotatedTarget>{comments}</owl:Axiom></rdf:RDF>"
    );
    let location = shop();
    let input = FormatInput::new(held(&document), &location, DocumentSyntax::RdfXml);
    // A summary makes no axiom, so nothing after the header could report it.
    let summary = RdfFormat::new(RdfXmlTriples)
        .with_limits(SMALL)
        .summarize(input)
        .await;
    let error = summary.map(|_| ()).unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::Limit, "{error}");
}

#[tokio::test]
async fn an_import_without_an_iri_is_an_error() {
    let import = Triple::new(
        Subject::Iri(iri(SHOP)),
        iri(&format!("{OWL}imports")),
        Term::Literal(Literal::string("https://example.com/sales")),
    );
    let error = read(vec![typed(SHOP, "Ontology"), import])
        .await
        .unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::Refused, "{error}");
    assert!(error.to_string().contains("owl:imports"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_document_is_read_on_another_task() {
    let read = tokio::spawn(items(MappingRefusals::Fail, sales()));
    assert_eq!(read.await.unwrap().len(), 4);
}

/// What the codec left out is in the opened document and in its summary, and in
/// the message when the document has no ontology.
#[tokio::test]
async fn statements_of_named_graphs_are_never_left_out_silently() {
    let format = RdfFormat::new(WithNamedGraphs(NonZeroU64::new(3).unwrap()));
    let location = shop();
    let input = |text: &str| FormatInput::new(held(text), &location, DocumentSyntax::RdfXml);

    let opened = format.open(input(DOCUMENT), sales()).await.unwrap();
    assert_eq!(opened.passed_over().named_graph_statements, 3);
    let summary = format.summarize(input(DOCUMENT)).await.unwrap();
    assert_eq!(summary.passed_over().named_graph_statements, 3);

    let empty = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"/>"#;
    let error = format.summarize(input(empty)).await.unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::Header);
    assert_eq!(
        error.to_string(),
        "the document must type one node owl:Ontology; \
         3 statements in named graphs were not read"
    );
}
