//! An axiom as deep as the default limit allows fits the stack of a normal
//! thread, also without optimisation.
mod support;
use owl_rdf_mapping::{
    CancellationToken, LimitReached, Limits, MappingError, ReadError, read_axiom,
};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression, DataRange,
    ObjectPropertyExpression,
};
use support::{Graph, declaration, iri, map_axiom, run};

/// The main thread of Windows has 1 MiB, a thread of Rust 2 MiB. A program
/// is only shipped with optimisation, so the smaller one counts there.
const STACK: usize = if cfg!(debug_assertions) {
    2 << 20
} else {
    1 << 20
};
const AMPLE: usize = 256 << 20;

/// One way in which an axiom nests.
#[derive(Debug, Clone, Copy)]
enum Nesting {
    Complement,
    Intersection,
    Union,
    SomeValuesFrom,
    AllValuesFrom,
    MinCardinality,
    DataComplement,
    DataIntersection,
    DataQuantifier,
    Annotation,
}

impl Nesting {
    const ALL: [Self; 10] = [
        Self::Complement,
        Self::Intersection,
        Self::Union,
        Self::SomeValuesFrom,
        Self::AllValuesFrom,
        Self::MinCardinality,
        Self::DataComplement,
        Self::DataIntersection,
        Self::DataQuantifier,
        Self::Annotation,
    ];

    fn axiom(self, levels: usize) -> Axiom {
        let named = || ClassExpression::named(iri("urn:A"));
        match self {
            Self::DataComplement | Self::DataIntersection => {
                Axiom::datatype_definition(iri("urn:D"), self.range(levels))
            }
            Self::DataQuantifier => Axiom::sub_class_of(
                named(),
                ClassExpression::data_some_values_from(
                    vec![iri("urn:d")],
                    Self::DataComplement.range(levels),
                )
                .unwrap(),
            ),
            Self::Annotation => {
                let text = |level| AnnotationValue::Iri(iri(&format!("urn:v{level}")));
                let annotation =
                    (1..levels).fold(Annotation::new(iri("urn:note"), text(0)), |inner, level| {
                        Annotation::new(iri("urn:note"), text(level))
                            .with_annotations(AxiomAnnotations::new(vec![inner]))
                    });
                Axiom::sub_class_of(named(), ClassExpression::named(iri("urn:B")))
                    .with_annotations(AxiomAnnotations::new(vec![annotation]))
            }
            _ => Axiom::sub_class_of(
                named(),
                (0..levels).fold(ClassExpression::named(iri("urn:B")), |inner, _| {
                    self.class(inner)
                }),
            ),
        }
    }

    fn class(self, inner: ClassExpression) -> ClassExpression {
        let other = ClassExpression::named(iri("urn:C"));
        let property = ObjectPropertyExpression::named(iri("urn:p"));
        match self {
            Self::Intersection => {
                ClassExpression::object_intersection_of(vec![inner, other]).unwrap()
            }
            Self::Union => ClassExpression::object_union_of(vec![inner, other]).unwrap(),
            Self::SomeValuesFrom => ClassExpression::object_some_values_from(property, inner),
            Self::AllValuesFrom => ClassExpression::object_all_values_from(property, inner),
            Self::MinCardinality => ClassExpression::ObjectMinCardinality {
                cardinality: owl_structural_model::Cardinality::from(2),
                property,
                filler: Box::new(inner),
            },
            _ => ClassExpression::object_complement_of(inner),
        }
    }

    fn range(self, levels: usize) -> DataRange {
        let string = || DataRange::datatype(iri("http://www.w3.org/2001/XMLSchema#string"));
        let integer = || DataRange::datatype(iri("http://www.w3.org/2001/XMLSchema#integer"));
        (0..levels).fold(string(), |inner, _| match self {
            Self::DataIntersection => {
                DataRange::data_intersection_of(vec![inner, integer()]).unwrap()
            }
            _ => DataRange::data_complement_of(inner),
        })
    }

    /// Whether the axiom of `levels` levels is written and read back; false
    /// if it is beyond the limit of depth.
    fn round_trips(self, levels: usize) -> bool {
        let (limits, token) = (Limits::default(), CancellationToken::default());
        let axiom = self.axiom(levels);
        let mapped = match map_axiom(&axiom, iri("urn:s"), &limits, &token) {
            Ok(mapped) => mapped,
            Err(MappingError::Limit(LimitReached::Depth(64))) => return false,
            Err(error) => panic!("{self:?} of {levels} levels: {error}"),
        };
        let mut rows = mapped.triples;
        rows.extend([
            declaration("urn:p", "ObjectProperty"),
            declaration("urn:d", "DatatypeProperty"),
            triple_datatype(),
        ]);
        match run(read_axiom(
            &mapped.root,
            &Graph::new(rows),
            &owl_rdf_mapping::DocumentDeclarations,
            &limits,
            &token,
        )) {
            Ok(read) => {
                assert!(read == axiom, "{self:?} of {levels} levels differs");
                true
            }
            Err(ReadError::Mapping(MappingError::Limit(LimitReached::Depth(64)))) => false,
            Err(error) => panic!("{self:?} of {levels} levels: {error}"),
        }
    }

    fn on_stack<T: Send>(stack: usize, work: impl FnOnce() -> T + Send) -> T {
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .stack_size(stack)
                .spawn_scoped(scope, work)
                .unwrap()
                .join()
                .unwrap()
        })
    }
}

fn triple_datatype() -> rdf_structural_model::Triple {
    use rdf_structural_model::{Subject, Term};
    support::triple(
        Subject::Iri(iri("urn:D")),
        support::RDF,
        "type",
        Term::Iri(support::vocab(support::RDFS, "Datatype")),
    )
}

#[test]
fn an_axiom_of_the_greatest_depth_fits_a_normal_stack() {
    for nesting in Nesting::ALL {
        let deepest = Nesting::on_stack(AMPLE, move || {
            (1..=65)
                .take_while(|levels| nesting.round_trips(*levels))
                .count()
        });
        assert!((30..=64).contains(&deepest), "{nesting:?}: {deepest}");
        assert!(Nesting::on_stack(STACK, move || nesting.round_trips(deepest)));
    }
}
