//! Forward mapping from selected OWL 2 structural axioms to RDF triples.

use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, AxiomKind, ClassExpression, ClassExpressionKind, EntityKind};
use rdf_structural_model::{Subject, Term, Triple};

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
}

/// Apply Table 1 of [OWL 2 Mapping to RDF Graphs, Second Edition] to
/// an unannotated declaration or a subclass relationship between named classes.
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
        Axiom::Declaration { annotations, .. } | Axiom::SubClassOf { annotations, .. }
            if !annotations.is_empty() =>
        {
            return Err(MapError::Annotations { kind: axiom.kind() });
        }
        Axiom::Declaration { entity, .. } => Triple::new(
            Subject::Iri(entity.iri().clone()),
            vocabulary("http://www.w3.org/1999/02/22-rdf-syntax-ns#type"),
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
        _ => return Err(MapError::AxiomFamily { kind: axiom.kind() }),
    };
    Ok(MappedTriple { triple, origin })
}

fn vocabulary(value: &'static str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).expect("hardcoded mapping vocabulary is an absolute IRI")
}
