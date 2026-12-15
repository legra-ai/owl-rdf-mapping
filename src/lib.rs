//! Bounded forward and rooted asynchronous reverse mapping for selected OWL axioms.

use iri_rfc3987::Iri;
use owl_structural_model::{
    Axiom, AxiomKind, ClassExpression, ClassExpressionKind, EntityKind, Individual,
    ObjectPropertyExpression,
};
use rdf_structural_model::{Subject, Term, Triple};

mod header;
pub use header::{HeaderMapError, map_ontology_header};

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
    use ObjectPropertyExpression::Named;

    let (property, class) = match axiom {
        Axiom::FunctionalObjectProperty {
            property: Named(property),
            ..
        }
        | Axiom::FunctionalDataProperty { property, .. } => {
            (property, "http://www.w3.org/2002/07/owl#FunctionalProperty")
        }
        Axiom::InverseFunctionalObjectProperty {
            property: Named(property),
            ..
        } => (
            property,
            "http://www.w3.org/2002/07/owl#InverseFunctionalProperty",
        ),
        Axiom::ReflexiveObjectProperty {
            property: Named(property),
            ..
        } => (property, "http://www.w3.org/2002/07/owl#ReflexiveProperty"),
        Axiom::IrreflexiveObjectProperty {
            property: Named(property),
            ..
        } => (
            property,
            "http://www.w3.org/2002/07/owl#IrreflexiveProperty",
        ),
        Axiom::SymmetricObjectProperty {
            property: Named(property),
            ..
        } => (property, "http://www.w3.org/2002/07/owl#SymmetricProperty"),
        Axiom::AsymmetricObjectProperty {
            property: Named(property),
            ..
        } => (property, "http://www.w3.org/2002/07/owl#AsymmetricProperty"),
        Axiom::TransitiveObjectProperty {
            property: Named(property),
            ..
        } => (property, "http://www.w3.org/2002/07/owl#TransitiveProperty"),
        _ => return Err(MapError::AxiomFamily { kind: axiom.kind() }),
    };
    if !axiom.annotations().is_empty() {
        return Err(MapError::Annotations { kind: axiom.kind() });
    }
    Ok(Triple::new(
        Subject::Iri(property.clone()),
        vocabulary(RDF_TYPE),
        Term::Iri(vocabulary(class)),
    ))
}

fn vocabulary(value: &'static str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).expect("hardcoded mapping vocabulary is an absolute IRI")
}

mod bounded;
mod decode;
mod encode;
pub use bounded::{
    CancellationToken, Limits, MappingError, Pattern, RdfRead, ReadError, TripleCursor, TripleSink,
};
pub use decode::read_axiom;
pub use encode::{MappedAxiom, emit_axiom, map_axiom};

mod decode_annotations;

mod preflight;

mod assertions;
