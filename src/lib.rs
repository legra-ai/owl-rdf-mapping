//! Bounded forward and rooted asynchronous reverse mapping for selected OWL axioms.

use iri_rfc3987::Iri;
use owl_structural_model::{
    Axiom, AxiomKind, ClassExpression, ClassExpressionKind, EntityKind, Individual,
    ObjectPropertyExpression,
};
use rdf_structural_model::{Subject, Term, Triple};

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";

/// A mapped RDF statement with its caller-owned origin.
///
/// Origin data remains separate from the RDF statement. Two axiom occurrences
/// can yield equal RDF triples with different origins.
#[derive(Debug, PartialEq, Eq)]
pub struct MappedTriple<P> {
    pub triple: Triple,
    pub origin: P,
}

/// Structural input outside this mapping slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MapError {
    #[error("RDF mapping for {kind:?} is outside the named-axiom slice")]
    AxiomFamily { kind: AxiomKind },
    #[error("RDF mapping for annotations on {kind:?} is outside the named-axiom slice")]
    Annotations { kind: AxiomKind },
    #[error("the subclass expression {kind:?} requires a structural RDF mapping")]
    ComplexSubclass { kind: ClassExpressionKind },
    #[error("the superclass expression {kind:?} requires a structural RDF mapping")]
    ComplexSuperclass { kind: ClassExpressionKind },
    #[error("the assertion class expression {kind:?} requires a structural RDF mapping")]
    ComplexAssertionClass { kind: ClassExpressionKind },
    #[error("{kind:?} requires RDF blank-node mapping for an anonymous individual")]
    AnonymousIndividual { kind: AxiomKind },
}

/// Apply Table 1 of [OWL 2 Mapping to RDF Graphs, Second Edition] to
/// an unannotated declaration, a subclass relationship between named classes,
/// a positive class or object-property assertion with named operands, or a
/// characteristic of a named object or data property. An inverse object-property
/// assertion uses the named predicate with exchanged subject and object.
///
/// Each successful call produces one RDF triple and retains its origin. This
/// is a pure mapping with no ontology storage or graph state. The caller
/// selects any destination graph and decides whether to aggregate provenance.
///
/// [OWL 2 Mapping to RDF Graphs, Second Edition]: https://www.w3.org/TR/2012/REC-owl2-mapping-to-rdf-20121211/#Mapping_from_the_Structural_Specification_to_RDF_Graphs
pub fn map_named_axiom<L, B, P>(
    axiom: &Axiom<L, B>,
    origin: P,
) -> Result<MappedTriple<P>, MapError> {
    let triple = match axiom {
        Axiom::Declaration { annotations, .. }
        | Axiom::SubClassOf { annotations, .. }
        | Axiom::ClassAssertion { annotations, .. }
        | Axiom::ObjectPropertyAssertion { annotations, .. }
            if !annotations.is_empty() =>
        {
            return Err(MapError::Annotations { kind: axiom.kind() });
        }
        Axiom::Declaration { entity, .. } => Triple::new(
            Subject::Iri(entity.iri().clone()),
            vocabulary(RDF_TYPE),
            Term::Iri(vocabulary(match entity.kind() {
                EntityKind::Class => "http://www.w3.org/2002/07/owl#Class",
                EntityKind::ObjectProperty => "http://www.w3.org/2002/07/owl#ObjectProperty",
                EntityKind::DataProperty => "http://www.w3.org/2002/07/owl#DatatypeProperty",
                EntityKind::AnnotationProperty => {
                    "http://www.w3.org/2002/07/owl#AnnotationProperty"
                }
                EntityKind::NamedIndividual => "http://www.w3.org/2002/07/owl#NamedIndividual",
                EntityKind::Datatype => "http://www.w3.org/2000/01/rdf-schema#Datatype",
            })),
        ),
        Axiom::SubClassOf {
            sub_class,
            super_class,
            ..
        } => {
            let ClassExpression::Named(sub) = sub_class else {
                return Err(MapError::ComplexSubclass {
                    kind: sub_class.kind(),
                });
            };
            let ClassExpression::Named(sup) = super_class else {
                return Err(MapError::ComplexSuperclass {
                    kind: super_class.kind(),
                });
            };
            Triple::new(
                Subject::Iri(sub.clone()),
                vocabulary("http://www.w3.org/2000/01/rdf-schema#subClassOf"),
                Term::Iri(sup.clone()),
            )
        }
        Axiom::ClassAssertion {
            class, individual, ..
        } => {
            let ClassExpression::Named(class) = class else {
                return Err(MapError::ComplexAssertionClass { kind: class.kind() });
            };
            let Individual::Named(individual) = individual else {
                return Err(MapError::AnonymousIndividual { kind: axiom.kind() });
            };
            Triple::new(
                Subject::Iri(individual.clone()),
                vocabulary(RDF_TYPE),
                Term::Iri(class.clone()),
            )
        }
        Axiom::ObjectPropertyAssertion {
            property,
            source,
            target,
            ..
        } => {
            let (Individual::Named(source), Individual::Named(target)) = (source, target) else {
                return Err(MapError::AnonymousIndividual { kind: axiom.kind() });
            };
            let (subject, predicate, object) = match property {
                ObjectPropertyExpression::Named(iri) => (source, iri, target),
                ObjectPropertyExpression::InverseOf(iri) => (target, iri, source),
            };
            Triple::new(
                Subject::Iri(subject.clone()),
                predicate.clone(),
                Term::Iri(object.clone()),
            )
        }
        _ => map_named_property_characteristic(axiom)?,
    };
    Ok(MappedTriple { triple, origin })
}

fn map_named_property_characteristic<L, B>(axiom: &Axiom<L, B>) -> Result<Triple, MapError> {
    let Some((
        CharacteristicProperty::Object(ObjectPropertyExpression::Named(property))
        | CharacteristicProperty::Data(property),
        class,
    )) = characteristic(axiom)
    else {
        return Err(MapError::AxiomFamily { kind: axiom.kind() });
    };
    if !axiom.annotations().is_empty() {
        return Err(MapError::Annotations { kind: axiom.kind() });
    }
    Ok(characteristic_triple(Subject::Iri(property.clone()), class))
}

fn characteristic_triple(property: Subject, class: &str) -> Triple {
    Triple::new(
        property,
        vocabulary(RDF_TYPE),
        Term::Iri(encode::iri(encode::OWL, class)),
    )
}

enum CharacteristicProperty<'a> {
    Object(&'a ObjectPropertyExpression),
    Data(&'a Iri<String>),
}
fn characteristic<L, B>(axiom: &Axiom<L, B>) -> Option<(CharacteristicProperty<'_>, &'static str)> {
    use CharacteristicProperty::{Data, Object};
    Some(match axiom {
        Axiom::FunctionalObjectProperty { property, .. } => {
            (Object(property), "FunctionalProperty")
        }
        Axiom::FunctionalDataProperty { property, .. } => (Data(property), "FunctionalProperty"),
        Axiom::InverseFunctionalObjectProperty { property, .. } => {
            (Object(property), "InverseFunctionalProperty")
        }
        Axiom::ReflexiveObjectProperty { property, .. } => (Object(property), "ReflexiveProperty"),
        Axiom::IrreflexiveObjectProperty { property, .. } => {
            (Object(property), "IrreflexiveProperty")
        }
        Axiom::SymmetricObjectProperty { property, .. } => (Object(property), "SymmetricProperty"),
        Axiom::AsymmetricObjectProperty { property, .. } => {
            (Object(property), "AsymmetricProperty")
        }
        Axiom::TransitiveObjectProperty { property, .. } => {
            (Object(property), "TransitiveProperty")
        }
        _ => return None,
    })
}

fn vocabulary(value: &'static str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).expect("hardcoded mapping vocabulary is an absolute IRI")
}

mod bounded;
mod budget;
mod limits;
pub use limits::{LimitReached, Limits};
pub mod cache;
mod consumption;
pub use consumption::{Complete, ConsumptionRead, Coverage, LeftoversUnchecked};
pub mod leftover;
pub use leftover::{TrackedGraph, WithoutLeftoverDetection};
mod decode;
mod encode;
pub mod index;
pub mod vocabulary;
pub use bounded::{
    CancellationToken, ExpectedProperty, MappingError, OwnedPattern, Pattern, RdfRead, ReadError,
    TripleCursor, TripleSink,
};
pub use decode::read_axiom;
pub use encode::{
    HeaderError, HeaderItem, HeaderItems, HeaderMapError, OntologyHeader, emit_axiom,
};

mod preflight;

mod implied;
mod redundant;
mod row;
pub use row::Row;
mod reserved;

mod declarations;
pub use declarations::{
    CoveringDeclarations, DeclarationLookup, DeclaredKinds, DocumentDeclarations,
};

mod document;
pub use document::{DocumentEntry, DocumentItem, DocumentReader, OntologyNode};

mod assertions;

#[cfg(feature = "format")]
mod format;
#[cfg(feature = "format")]
pub use format::{
    MappedItems, MappingRefusals, PropertyReading, RdfDocument, RdfFormat, RefusalKind,
    RefusalObserver, RefusalTally, RefusedStatement, UndeclaredProperties, UndeclaredProperty,
    UndeclaredPropertyObserver,
};
