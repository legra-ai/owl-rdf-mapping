//! Properties without a declaration: refused, or read as annotation properties
//! when the caller asks for it and the documents give reason to.

use std::sync::{Arc, Mutex};

use futures_util::{StreamExt, stream};
use iri_rfc3987::Iri;
use owl_rdf_mapping::{
    MappingRefusals, PropertyReading, RdfDocument, RefusalTally, UndeclaredProperties,
    UndeclaredProperty, UndeclaredPropertyObserver,
};
use owl_structural_model::{
    AxiomKind, DeclarationContext, DeclarationFacts, DocumentItem, DocumentLocation, EntityKind,
    FormatError, FormatErrorKind, NoDeclarations, PropertyUse,
};
use rdf_structural_model::{BlankNodeId, Subject, Term, Triple};

/// The prefixes of the test documents.
const PREFIXES: [(&str, &str); 4] = [
    ("rdf:", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
    ("rdfs:", "http://www.w3.org/2000/01/rdf-schema#"),
    ("owl:", "http://www.w3.org/2002/07/owl#"),
    ("ex:", "https://example.com/library#"),
];

/// A library that describes itself, a class and a property with properties
/// that it doesn't declare, and uses one of them for a book too.
const LIBRARY: &str = "ex:library rdf:type owl:Ontology
    ex:library ex:maintainer ex:Team
    ex:Book rdf:type owl:Class
    ex:Book ex:note ex:Paper
    ex:lentTo rdf:type owl:ObjectProperty
    ex:lentTo ex:note ex:Reader
    ex:atlas rdf:type owl:NamedIndividual
    ex:atlas rdf:type ex:Book
    ex:atlas ex:note ex:Large";

/// Only a book has the property `ex:note` here.
const SHELF: &str = "ex:shelf rdf:type owl:Ontology
    ex:Book rdf:type owl:Class
    ex:atlas rdf:type owl:NamedIndividual
    ex:atlas ex:note ex:Large";

fn iri(value: &str) -> Iri<String> {
    let expanded = PREFIXES
        .iter()
        .find_map(|(prefix, namespace)| Some(format!("{namespace}{}", value.strip_prefix(prefix)?)))
        .expect("a known prefix");
    Iri::parse_owned(expanded).unwrap()
}

/// One statement per line; a name with `_:` is a blank node.
fn triples(document: &str) -> Vec<Result<Triple, FormatError>> {
    let node = |value: &str| {
        let label = value.strip_prefix("_:")?;
        Some(BlankNodeId::try_new(iri("ex:document"), label.to_owned()).unwrap())
    };
    let triple = |line: &str| {
        let [subject, predicate, object] = line
            .split_whitespace()
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let subject = node(subject).map_or_else(|| Subject::Iri(iri(subject)), Subject::BlankNode);
        let object = node(object).map_or_else(|| Term::Iri(iri(object)), Term::BlankNode);
        Ok(Triple::new(subject, iri(predicate), object))
    };
    document.lines().map(triple).collect()
}

/// Keeps what it is told.
#[derive(Debug, Default)]
struct Report(Mutex<Vec<(Iri<String>, u64, PropertyReading)>>);

impl UndeclaredPropertyObserver for Report {
    fn undeclared(&self, property: UndeclaredProperty<'_>) {
        assert_eq!(property.location(), &location());
        let found = (
            property.property().clone(),
            property.statements(),
            property.reading(),
        );
        self.0.lock().unwrap().push(found);
    }
}

impl Report {
    /// What was told, in the order of the names.
    fn told(&self) -> Vec<(Iri<String>, u64, PropertyReading)> {
        let mut told = self.0.lock().unwrap().clone();
        told.sort_by(|left, right| left.0.as_str().cmp(right.0.as_str()));
        told
    }
}

fn location() -> DocumentLocation {
    DocumentLocation::new(iri("ex:document"))
}

async fn document(text: &str) -> RdfDocument {
    RdfDocument::read(stream::iter(triples(text)), &location())
        .await
        .unwrap()
}

/// What an importing document learns of `text`.
async fn summary(text: &str, undeclared: UndeclaredProperties) -> DeclarationFacts {
    let read = document(text).await.with_undeclared_properties(undeclared);
    read.into_summary().split().1
}

/// The same with the option.
async fn guessed(text: &str) -> DeclarationFacts {
    let report = Arc::new(Report::default());
    summary(text, UndeclaredProperties::ReadAsAnnotation(report)).await
}

/// The kinds of the axioms of `text`, what was refused, and what was reported.
async fn read<D: DeclarationContext + 'static>(
    text: &str,
    imports: D,
) -> (
    Vec<AxiomKind>,
    u64,
    Vec<(Iri<String>, u64, PropertyReading)>,
) {
    let (report, tally) = (Arc::new(Report::default()), RefusalTally::default());
    let opened = document(text)
        .await
        .with_undeclared_properties(UndeclaredProperties::ReadAsAnnotation(report.clone()))
        .open(&MappingRefusals::Skip(tally.clone()), imports);
    let items: Vec<_> = opened.split().1.collect().await;
    let kinds = items.into_iter().filter_map(|item| match item.unwrap() {
        DocumentItem::Axiom(axiom) => Some(axiom.kind()),
        _ => None,
    });
    (kinds.collect(), tally.total(), report.told())
}

fn count(kinds: &[AxiomKind], wanted: AxiomKind) -> usize {
    kinds.iter().filter(|kind| **kind == wanted).count()
}

#[tokio::test]
async fn a_property_without_a_declaration_is_refused_by_default() {
    let opened = document(LIBRARY)
        .await
        .open(&MappingRefusals::default(), NoDeclarations);
    let items: Vec<_> = opened.split().1.collect().await;
    let error = items.last().unwrap().as_ref().unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::Refused, "{error}");
}

#[tokio::test]
async fn a_property_of_a_header_a_class_or_a_property_is_read_and_reported_once() {
    let (kinds, refused, told) = read(LIBRARY, NoDeclarations).await;
    assert_eq!(refused, 0);
    assert_eq!(count(&kinds, AxiomKind::AnnotationAssertion), 3);
    assert_eq!(
        told,
        [
            (iri("ex:maintainer"), 1, PropertyReading::Annotation),
            (iri("ex:note"), 3, PropertyReading::Annotation),
        ]
    );
}

#[tokio::test]
async fn a_property_in_the_logic_stays_refused() {
    for logic in [
        "_:r owl:onProperty ex:note",
        "ex:note rdfs:domain ex:Book",
        "ex:note rdfs:range ex:Book",
        "ex:note rdfs:subPropertyOf ex:lentTo",
        "ex:lentTo rdfs:subPropertyOf ex:note",
        "ex:note owl:inverseOf ex:lentTo",
        "ex:lentTo owl:equivalentProperty ex:note",
        "ex:note owl:propertyDisjointWith ex:lentTo",
        "ex:note owl:propertyChainAxiom _:list",
        "_:denial owl:assertionProperty ex:note",
        "ex:note rdf:type owl:FunctionalProperty",
    ] {
        let (kinds, refused, told) = read(&format!("{LIBRARY}\n{logic}"), NoDeclarations).await;
        assert_eq!(count(&kinds, AxiomKind::AnnotationAssertion), 0, "{logic}");
        assert!(refused >= 3, "{logic}: {refused}");
        let maintainer = (iri("ex:maintainer"), 1, PropertyReading::Annotation);
        assert_eq!(told, [maintainer], "{logic}");
    }
}

/// A list of `ex:lentTo` and `ex:note`.
const LIST: &str = "_:one rdf:first ex:lentTo
    _:one rdf:rest _:two
    _:two rdf:first ex:note
    _:two rdf:rest rdf:nil";

#[tokio::test]
async fn a_member_of_a_list_of_properties_is_in_the_logic_whatever_the_order() {
    for owner in [
        "ex:lentTo owl:propertyChainAxiom _:one",
        "ex:Book owl:hasKey _:one",
        "_:r owl:onProperties _:one",
        "_:d rdf:type owl:AllDisjointProperties\n_:d owl:members _:one",
        "_:d owl:members _:one\n_:d rdf:type owl:AllDisjointProperties",
    ] {
        let backwards = LIST.lines().rev().collect::<Vec<_>>().join("\n");
        for document in [
            [LIBRARY, LIST, owner],
            [LIBRARY, owner, LIST],
            [LIST, owner, LIBRARY],
            [owner, &backwards, LIBRARY],
        ] {
            let facts = guessed(&document.join("\n")).await;
            let expected = PropertyUse::NONE.annotating().in_logic();
            assert_eq!(facts.use_of(&iri("ex:note")), expected, "{document:?}");
        }
    }
}

#[tokio::test]
async fn a_member_of_another_list_is_not_in_the_logic() {
    // The chain has a list of its own; the individuals are in another one.
    let document = format!(
        "{LIBRARY}\n{LIST}
        ex:lentTo owl:propertyChainAxiom _:chain
        _:chain rdf:first ex:lentTo
        _:chain rdf:rest rdf:nil
        _:d rdf:type owl:AllDifferent
        _:d owl:members _:people
        _:people rdf:first ex:Ann
        _:people rdf:rest _:one"
    );
    let facts = guessed(&document).await;
    assert_eq!(
        facts.use_of(&iri("ex:note")),
        PropertyUse::NONE.annotating()
    );
    assert_eq!(facts.use_of(&iri("ex:Ann")), PropertyUse::NONE);
}

#[tokio::test]
async fn a_list_that_returns_to_itself_is_read_once() {
    let document = format!(
        "{LIBRARY}
        ex:lentTo owl:propertyChainAxiom _:one
        _:one rdf:first ex:note
        _:one rdf:rest _:one"
    );
    let facts = guessed(&document).await;
    assert!(facts.use_of(&iri("ex:note")).is_in_logic());
}

#[tokio::test]
async fn a_property_of_individuals_and_a_class_without_a_declaration_stay_refused() {
    let (_, refused, told) = read(SHELF, NoDeclarations).await;
    assert_eq!((refused, told), (1, vec![]));

    let typed = "ex:shelf rdf:type owl:Ontology
        ex:atlas rdf:type owl:NamedIndividual
        ex:atlas rdf:type ex:Book";
    assert_eq!(read(typed, NoDeclarations).await.1, 1);
}

#[tokio::test]
async fn the_uses_of_an_import_count() {
    let note = iri("ex:note");

    let library = guessed(LIBRARY).await;
    assert_eq!(library.use_of(&note), PropertyUse::NONE.annotating());
    assert!(library.kinds_of(&note).is_empty());
    let (kinds, refused, told) = read(SHELF, library).await;
    assert_eq!(
        (refused, count(&kinds, AxiomKind::AnnotationAssertion)),
        (0, 1)
    );
    assert_eq!(told, [(note.clone(), 1, PropertyReading::Annotation)]);

    // An import that uses it in the logic is a reason against it.
    let logic = "ex:rules rdf:type owl:Ontology\nex:note rdfs:domain ex:Book";
    let rules = guessed(logic).await;
    assert_eq!(rules.use_of(&note), PropertyUse::NONE.in_logic());
    assert_eq!(read(LIBRARY, rules).await.1, 3);

    // A summary that nobody asked for the uses has none.
    let strict = summary(LIBRARY, UndeclaredProperties::Refuse).await;
    assert_eq!(strict.use_of(&note), PropertyUse::NONE);
}

#[tokio::test]
async fn a_declaration_of_an_import_comes_first_and_the_report_says_so() {
    let import = "ex:words rdf:type owl:Ontology\nex:note rdf:type owl:ObjectProperty";
    let words = summary(import, UndeclaredProperties::Refuse).await;
    let (kinds, refused, told) = read(LIBRARY, words).await;
    assert_eq!(refused, 0);
    assert_eq!(count(&kinds, AxiomKind::ObjectPropertyAssertion), 3);
    let declared = PropertyReading::Declared(EntityKind::ObjectProperty);
    assert_eq!(
        told,
        [
            (iri("ex:maintainer"), 1, PropertyReading::Annotation),
            (iri("ex:note"), 3, declared),
        ]
    );

    // Declared as an annotation property, there is nothing to report.
    let import = "ex:words rdf:type owl:Ontology\nex:note rdf:type owl:AnnotationProperty";
    let words = summary(import, UndeclaredProperties::Refuse).await;
    assert_eq!(read(LIBRARY, words).await.2.len(), 1);
}
