//! The public rooted reverse-mapping entry point.
use super::relations::{IndividualRelation, PropertyRelation};
use super::{ClassConstructor, Decoder, object_property_schema};
use crate::bounded::Budget;
use crate::encode::name;
use crate::encode::{OWL, RDF, RDFS, term};
use crate::{
    CancellationToken, DeclarationLookup, Limits, MappingError, Pattern, RdfRead, ReadError, Row,
};
use owl_structural_model::{Axiom, Entity, EntityKind, SubObjectPropertyExpression};
use rdf_structural_model::{Subject, Term, Triple};

/// Reverse one explicit main triple from a selected RDF graph.
///
/// This is an axiom-local supported subset, not the W3C ontology-loading phases.
/// Object restrictions and chains require explicit owl:ObjectProperty declarations for named
/// properties and refuse missing/conflicting data-property typing. Supply such
/// context separately: forward expression mapping does not invent declarations.
/// Literal-valued restrictions require an explicit owl:DatatypeProperty declaration.
/// The root must actually occur in the graph. No duplicate unannotated axiom is
/// emitted when a matching owl:Axiom descriptor exists. Multiple matching
/// descriptors are ambiguous and rejected. Positive class/object/data assertions
/// on named or anonymous individuals require explicit unconflicted class/property typing.
/// Inverse object assertion syntax maps back to a canonical named assertion with
/// swapped endpoints, since RDF erases that syntactic distinction. Declaration
/// type objects remain declarations. Supported restrictions, property chains and
/// recursively nested annotations share the same bounds.
///
/// `declarations` supplies entity declarations made outside `graph`, such as
/// in the imports closure; pass [`crate::DocumentDeclarations`] when the graph
/// is the whole context.
pub async fn read_axiom<R: RdfRead, D: DeclarationLookup>(
    root: &Triple,
    graph: &R,
    declarations: &D,
    limits: &Limits,
    cancellation: &CancellationToken,
) -> Result<Axiom, ReadError<R::Error, D::Error>> {
    let root = Row::of(root);
    Decoder {
        main: &root,
        reader: graph,
        declarations,
        budget: Budget::new(limits, cancellation)?,
        recording: None,
    }
    .axiom()
    .await
}

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    /// Reverse the axiom whose main triple is `self.main`, first checking
    /// that the graph holds it.
    pub(crate) async fn axiom(&mut self) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        let root = self.main;
        let exists = self
            .contains(Pattern {
                subject: Some(root.subject()),
                predicate: Some(root.predicate()),
                object: Some(root.object()),
            })
            .await?;
        if !exists {
            return Err(MappingError::Malformed("main triple missing from graph").into());
        }
        self.graph_axiom().await
    }

    /// Reverse the axiom whose main triple `self.main` was read from the
    /// graph itself, as a document scan reads it.
    pub(crate) async fn graph_axiom(&mut self) -> Result<Axiom, ReadError<R::Error, D::Error>> {
        let root = self.main;
        let decoder = self;
        decoder.budget.triple(root)?;
        if root.predicate() == name(RDF, "type")
            && root.object() == name(OWL, "NegativePropertyAssertion")
        {
            return decoder.negative_assertion().await;
        }
        if root.predicate() == name(RDF, "type") && root.object() == name(OWL, "AllDisjointClasses")
        {
            return decoder.all_disjoint_classes().await;
        }
        if root.predicate() == name(RDF, "type")
            && (root.object() == name(OWL, "AllDisjointProperties")
                || root.object() == name(OWL, "AllDifferent"))
        {
            return decoder.nary_relation().await;
        }
        let axiom = if root.predicate() == name(OWL, "inverseOf") {
            decoder.inverse_properties().await?
        } else if let Some(relation) = PropertyRelation::of(root.predicate()) {
            decoder.property_relation(relation).await?
        } else if let Some(relation) = IndividualRelation::of(root.predicate()) {
            decoder.individual_relation(relation)?
        } else if root.predicate() == name(OWL, "disjointWith") {
            let left = decoder
                .expression(term(root.subject()), 1, &mut Vec::new())
                .await?;
            let right = decoder
                .expression(root.object().clone(), 1, &mut Vec::new())
                .await?;
            Axiom::disjoint_classes(vec![left, right])
                .map_err(|_| MappingError::Malformed("disjointWith requires distinct classes"))?
        } else if root.predicate() == name(OWL, "disjointUnionOf") {
            let Subject::Iri(class) = root.subject() else {
                return Err(
                    MappingError::Malformed("disjointUnionOf requires a named class").into(),
                );
            };
            decoder
                .expression(term(root.subject()), 1, &mut Vec::new())
                .await?;
            let members = decoder
                .class_list(root.object(), 1, &mut Vec::new())
                .await?;
            Axiom::disjoint_union(class.clone(), members)
                .map_err(|_| MappingError::Malformed("class list requires at least two operands"))?
        } else if root.predicate() == name(RDFS, "subClassOf") {
            let sub = decoder
                .expression(term(root.subject()), 1, &mut Vec::new())
                .await?;
            let sup = decoder
                .expression(root.object().clone(), 1, &mut Vec::new())
                .await?;
            Axiom::sub_class_of(sub, sup)
        } else if root.predicate() == name(RDFS, "subPropertyOf") {
            decoder.simple_subproperty().await?
        } else if root.predicate() == name(OWL, "propertyChainAxiom") {
            let sup = decoder.property(&term(root.subject()), 1).await?;
            let chain = decoder.chain(root.object()).await?;
            Axiom::sub_object_property_of(SubObjectPropertyExpression::Chain(chain), sup)
        } else if root.predicate() == name(OWL, "equivalentClass") {
            decoder.equivalence().await?
        } else if root.predicate() == name(OWL, "hasKey") {
            let class = decoder
                .expression(term(root.subject()), 1, &mut Vec::new())
                .await?;
            let properties = decoder.key(root.object()).await?;
            Axiom::HasKey {
                class,
                properties,
                annotations: Default::default(),
            }
        } else if root.predicate() == name(RDFS, "domain")
            || root.predicate() == name(RDFS, "range")
        {
            let is_domain = root.predicate() == name(RDFS, "domain");
            if let Subject::Iri(property) = root.subject() {
                decoder
                    .named_property_domain_or_range(property, root.object(), is_domain)
                    .await?
            } else {
                let property = decoder.property(&term(root.subject()), 1).await?;
                let class = decoder
                    .expression(root.object().clone(), 1, &mut Vec::new())
                    .await?;
                object_property_schema(property, class, is_domain)
            }
        } else if root.predicate() == name(RDF, "type") {
            let class = match root.object() {
                Term::Iri(value) => crate::assertions::characteristic_type(value),
                _ => None,
            };
            if let Some(class) = class {
                if let Subject::Iri(name) = root.subject() {
                    decoder.named_property_characteristic(name, class).await?
                } else {
                    let property = decoder.property(&term(root.subject()), 1).await?;
                    crate::assertions::object_property_characteristic(property, class)?
                }
            } else {
                if let Term::Iri(value) = root.object()
                    && let Some(kind) = crate::assertions::declaration_kind(value).or_else(|| {
                        crate::reserved::ImpliedDeclaration::replaces_triple(value)
                            .then_some(EntityKind::AnnotationProperty)
                    })
                {
                    let Subject::Iri(name) = root.subject() else {
                        return Err(
                            MappingError::Malformed("declaration requires named entity").into()
                        );
                    };
                    Axiom::declaration(Entity::new(kind, name.clone()))
                } else {
                    decoder.positive_assertion(root).await?
                }
            }
        } else if let Some(constructor) = ClassConstructor::of(root.predicate()) {
            decoder.named_class_construction(constructor).await?
        } else {
            decoder.positive_assertion(root).await?
        };
        let annotations = decoder
            .annotations(root, "Axiom", 1, &mut Vec::new())
            .await?;
        Ok(axiom.with_annotations(annotations))
    }
}
