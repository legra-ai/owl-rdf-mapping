//! At least one axiom of each family.
use iri_rfc3987::Iri;
use owl_structural_model::{
    AnnotationSubject, AnnotationValue, Axiom, AxiomKind, DataRange, Entity, KeyProperties,
    ObjectPropertyChain, ObjectPropertyExpression, OwlLiteral, SubObjectPropertyExpression,
    UnaryDataRange,
};
use rdf_structural_model::{Subject, Term, Triple};

use crate::support::{OWL, RDF, RDFS, iri, vocab};
use crate::terms::{class, integer, inverse, named, nobody, person, some};

/// What Mapping Table 1 says of the main triple.
#[derive(Clone)]
pub enum Main {
    Predicate(Iri<String>),
    /// A type statement about a node or an entity.
    Type(Iri<String>),
    /// The property of an assertion is the predicate.
    Exactly(Box<Triple>),
}

pub struct Case {
    pub axiom: Axiom,
    /// What is read back: the axiom itself, unless RDF cannot tell it from
    /// others that mean the same.
    pub back: Vec<Axiom>,
    pub main: Main,
}

impl Case {
    fn same(axiom: Axiom, main: Main) -> Self {
        Self {
            back: vec![axiom.clone()],
            axiom,
            main,
        }
    }

    pub fn of(kind: AxiomKind) -> Vec<Self> {
        match kind {
            AxiomKind::Declaration => declarations(),
            AxiomKind::SubClassOf => alike(
                rdfs("subClassOf"),
                [
                    Axiom::sub_class_of(class("A"), class("B")),
                    Axiom::sub_class_of(some("p", "A"), some("q", "B")),
                ],
            ),
            AxiomKind::EquivalentClasses => chain(
                [class("A"), some("p", "B"), class("C")],
                "equivalentClass",
                |classes| Axiom::equivalent_classes(classes).unwrap(),
            ),
            AxiomKind::DisjointClasses => vec![
                Self::same(
                    Axiom::disjoint_classes(vec![class("A"), class("B")]).unwrap(),
                    owl("disjointWith"),
                ),
                Self::same(
                    Axiom::disjoint_classes(vec![class("A"), class("B"), class("C")]).unwrap(),
                    typed("AllDisjointClasses"),
                ),
            ],
            AxiomKind::DisjointUnion => alike(
                owl("disjointUnionOf"),
                [Axiom::disjoint_union(iri("urn:A"), vec![class("B"), class("C")]).unwrap()],
            ),
            AxiomKind::SubObjectPropertyOf => sub_object_properties(),
            AxiomKind::FunctionalObjectProperty => {
                characteristic("FunctionalProperty", Axiom::functional_object_property)
            }
            AxiomKind::InverseFunctionalObjectProperty => characteristic(
                "InverseFunctionalProperty",
                Axiom::inverse_functional_object_property,
            ),
            AxiomKind::ReflexiveObjectProperty => {
                characteristic("ReflexiveProperty", Axiom::reflexive_object_property)
            }
            AxiomKind::IrreflexiveObjectProperty => {
                characteristic("IrreflexiveProperty", Axiom::irreflexive_object_property)
            }
            AxiomKind::SymmetricObjectProperty => {
                characteristic("SymmetricProperty", Axiom::symmetric_object_property)
            }
            AxiomKind::AsymmetricObjectProperty => {
                characteristic("AsymmetricProperty", Axiom::asymmetric_object_property)
            }
            AxiomKind::TransitiveObjectProperty => {
                characteristic("TransitiveProperty", Axiom::transitive_object_property)
            }
            AxiomKind::EquivalentObjectProperties => chain(
                [named("p"), inverse("q"), named("r")],
                "equivalentProperty",
                |properties| Axiom::equivalent_object_properties(properties).unwrap(),
            ),
            AxiomKind::DisjointObjectProperties => vec![
                Self::same(
                    Axiom::disjoint_object_properties(vec![named("p"), inverse("q")]).unwrap(),
                    owl("propertyDisjointWith"),
                ),
                Self::same(
                    Axiom::disjoint_object_properties(vec![named("p"), named("q"), named("r")])
                        .unwrap(),
                    typed("AllDisjointProperties"),
                ),
            ],
            AxiomKind::InverseObjectProperties => alike(
                owl("inverseOf"),
                [Axiom::inverse_object_properties(named("p"), named("q"))],
            ),
            AxiomKind::ObjectPropertyDomain => alike(
                rdfs("domain"),
                [
                    Axiom::object_property_domain(named("p"), class("A")),
                    Axiom::object_property_domain(inverse("p"), some("q", "A")),
                ],
            ),
            AxiomKind::ObjectPropertyRange => alike(
                rdfs("range"),
                [
                    Axiom::object_property_range(named("p"), class("A")),
                    Axiom::object_property_range(inverse("p"), some("q", "A")),
                ],
            ),
            AxiomKind::SubDataPropertyOf => alike(
                rdfs("subPropertyOf"),
                [Axiom::sub_data_property_of(iri("urn:d"), iri("urn:e"))],
            ),
            AxiomKind::EquivalentDataProperties => {
                let properties = [iri("urn:d"), iri("urn:e"), iri("urn:f")];
                chain(properties, "equivalentProperty", |properties| {
                    Axiom::equivalent_data_properties(properties).unwrap()
                })
            }
            AxiomKind::DisjointDataProperties => vec![
                Self::same(
                    Axiom::disjoint_data_properties(vec![iri("urn:d"), iri("urn:e")]).unwrap(),
                    owl("propertyDisjointWith"),
                ),
                Self::same(
                    Axiom::disjoint_data_properties(vec![iri("urn:d"), iri("urn:e"), iri("urn:f")])
                        .unwrap(),
                    typed("AllDisjointProperties"),
                ),
            ],
            AxiomKind::DataPropertyDomain => alike(
                rdfs("domain"),
                [Axiom::data_property_domain(iri("urn:d"), class("A"))],
            ),
            AxiomKind::DataPropertyRange => alike(
                rdfs("range"),
                [
                    Axiom::data_property_range(iri("urn:d"), UnaryDataRange::datatype(integer())),
                    Axiom::data_property_range(
                        iri("urn:d"),
                        UnaryDataRange::datatype(iri("urn:D")),
                    ),
                ],
            ),
            AxiomKind::FunctionalDataProperty => vec![Self::same(
                Axiom::functional_data_property(iri("urn:d")),
                typed("FunctionalProperty"),
            )],
            AxiomKind::DatatypeDefinition => alike(
                owl("equivalentClass"),
                [Axiom::datatype_definition(
                    iri("urn:D"),
                    DataRange::datatype(integer()),
                )],
            ),
            AxiomKind::HasKey => alike(
                owl("hasKey"),
                [Axiom::has_key(
                    class("A"),
                    KeyProperties::try_new(vec![named("p"), inverse("q")], vec![iri("urn:d")])
                        .unwrap(),
                )],
            ),
            AxiomKind::SameIndividual => chain(
                [person("a"), nobody("b"), person("c")],
                "sameAs",
                |individuals| Axiom::same_individual(individuals).unwrap(),
            ),
            AxiomKind::DifferentIndividuals => vec![
                Self::same(
                    Axiom::different_individuals(vec![person("a"), nobody("b")]).unwrap(),
                    owl("differentFrom"),
                ),
                Self::same(
                    Axiom::different_individuals(vec![person("a"), nobody("b"), person("c")])
                        .unwrap(),
                    typed("AllDifferent"),
                ),
            ],
            AxiomKind::ClassAssertion => vec![
                Self::same(
                    Axiom::class_assertion(class("A"), person("a")),
                    Main::Type(iri("urn:A")),
                ),
                Self::same(
                    Axiom::class_assertion(some("p", "A"), nobody("a")),
                    Main::Predicate(vocab(RDF, "type")),
                ),
            ],
            AxiomKind::ObjectPropertyAssertion => object_assertions(),
            AxiomKind::NegativeObjectPropertyAssertion => alike(
                typed("NegativePropertyAssertion"),
                [
                    Axiom::negative_object_property_assertion(named("p"), person("a"), nobody("b")),
                    Axiom::negative_object_property_assertion(
                        inverse("p"),
                        person("a"),
                        person("b"),
                    ),
                ],
            ),
            AxiomKind::DataPropertyAssertion => vec![Self::same(
                Axiom::data_property_assertion(
                    iri("urn:d"),
                    person("a"),
                    OwlLiteral::string("value"),
                ),
                Main::Exactly(Box::new(Triple::new(
                    subject("urn:a"),
                    iri("urn:d"),
                    Term::Literal(OwlLiteral::string("value")),
                ))),
            )],
            AxiomKind::NegativeDataPropertyAssertion => alike(
                typed("NegativePropertyAssertion"),
                [Axiom::negative_data_property_assertion(
                    iri("urn:d"),
                    person("a"),
                    OwlLiteral::string("value"),
                )],
            ),
            AxiomKind::AnnotationAssertion => vec![Self::same(
                Axiom::annotation_assertion(
                    iri("urn:remark"),
                    AnnotationSubject::Iri(iri("urn:A")),
                    AnnotationValue::Iri(iri("urn:page")),
                ),
                Main::Exactly(Box::new(Triple::new(
                    subject("urn:A"),
                    iri("urn:remark"),
                    Term::Iri(iri("urn:page")),
                ))),
            )],
            AxiomKind::SubAnnotationPropertyOf => alike(
                rdfs("subPropertyOf"),
                [Axiom::sub_annotation_property_of(
                    iri("urn:note"),
                    iri("urn:remark"),
                )],
            ),
            AxiomKind::AnnotationPropertyDomain => alike(
                rdfs("domain"),
                [Axiom::annotation_property_domain(
                    iri("urn:note"),
                    iri("urn:A"),
                )],
            ),
            AxiomKind::AnnotationPropertyRange => alike(
                rdfs("range"),
                [Axiom::annotation_property_range(
                    iri("urn:note"),
                    iri("urn:A"),
                )],
            ),
        }
    }
}

/// Cases that come back as they are, with one form of the main triple.
fn alike<const N: usize>(main: Main, axioms: [Axiom; N]) -> Vec<Case> {
    axioms
        .into_iter()
        .map(|axiom| Case::same(axiom, main.clone()))
        .collect()
}

/// Two operands come back as they are. Three are written as a chain of
/// triples, each of which is an axiom of its own when read.
fn chain<T: Clone>(
    operands: [T; 3],
    predicate: &str,
    axiom: impl Fn(Vec<T>) -> Axiom,
) -> Vec<Case> {
    vec![
        Case::same(axiom(operands[..2].to_vec()), owl(predicate)),
        Case {
            back: operands
                .windows(2)
                .map(|pair| axiom(pair.to_vec()))
                .collect(),
            axiom: axiom(operands.to_vec()),
            main: owl(predicate),
        },
    ]
}

fn declarations() -> Vec<Case> {
    [
        (Entity::class(iri("urn:new")), vocab(OWL, "Class")),
        (Entity::datatype(iri("urn:new")), vocab(RDFS, "Datatype")),
        (
            Entity::object_property(iri("urn:new")),
            vocab(OWL, "ObjectProperty"),
        ),
        (
            Entity::data_property(iri("urn:new")),
            vocab(OWL, "DatatypeProperty"),
        ),
        (
            Entity::annotation_property(iri("urn:new")),
            vocab(OWL, "AnnotationProperty"),
        ),
        (
            Entity::named_individual(iri("urn:new")),
            vocab(OWL, "NamedIndividual"),
        ),
    ]
    .into_iter()
    .map(|(entity, class)| Case::same(Axiom::declaration(entity), Main::Type(class)))
    .collect()
}

fn sub_object_properties() -> Vec<Case> {
    let chain = ObjectPropertyChain::try_new(vec![named("p"), inverse("q")]).unwrap();
    vec![
        Case::same(
            Axiom::sub_object_property_of(
                SubObjectPropertyExpression::Property(inverse("p")),
                named("q"),
            ),
            rdfs("subPropertyOf"),
        ),
        Case::same(
            Axiom::sub_object_property_of(SubObjectPropertyExpression::Chain(chain), named("r")),
            owl("propertyChainAxiom"),
        ),
    ]
}

/// An assertion with an inverse property is the triple of the property itself
/// with the ends exchanged, and comes back as that.
fn object_assertions() -> Vec<Case> {
    let plain = Axiom::object_property_assertion(named("p"), person("a"), person("b"));
    let main = Main::Exactly(Box::new(Triple::new(
        subject("urn:a"),
        iri("urn:p"),
        Term::Iri(iri("urn:b")),
    )));
    vec![
        Case::same(plain.clone(), main.clone()),
        Case {
            axiom: Axiom::object_property_assertion(inverse("p"), person("b"), person("a")),
            back: vec![plain],
            main,
        },
    ]
}

fn characteristic(class: &str, axiom: fn(ObjectPropertyExpression) -> Axiom) -> Vec<Case> {
    alike(typed(class), [axiom(named("p")), axiom(inverse("p"))])
}

fn owl(local: &str) -> Main {
    Main::Predicate(vocab(OWL, local))
}

fn rdfs(local: &str) -> Main {
    Main::Predicate(vocab(RDFS, local))
}

fn typed(local: &str) -> Main {
    Main::Type(vocab(OWL, local))
}

fn subject(name: &str) -> Subject {
    Subject::Iri(iri(name))
}
