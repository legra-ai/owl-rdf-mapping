//! Reverse mapping of the ontology header (Mapping §3.1.2).
use super::{Decoder, optional};
use crate::DocumentItem;
use crate::assertions::PropertyKind;
use crate::encode::name;
use crate::encode::{OWL, RDF, iri_ref};
use crate::{DeclarationLookup, HeaderItem, MappingError, Pattern, RdfRead, ReadError};
use owl_structural_model::OntologyId;
use rdf_structural_model::{Subject, Term};

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    /// The ontology ID whose `rdf:type owl:Ontology` triple is `self.main`.
    pub(crate) async fn ontology_id(
        &mut self,
    ) -> Result<OntologyId, ReadError<R::Error, D::Error>> {
        let main = self.main;
        self.budget.triple(main)?;
        let versions = self
            .rows(Pattern {
                subject: Some(main.subject()),
                predicate: Some(iri_ref(OWL, "versionIRI")),
                object: None,
            })
            .await?;
        let version = optional(&versions, OWL, "versionIRI")?;
        Ok(match (main.subject(), version) {
            (Subject::Iri(name), None) => OntologyId::named(name.clone()),
            (Subject::Iri(name), Some(Term::Iri(version))) => {
                OntologyId::versioned(name.clone(), version.clone())
            }
            (Subject::BlankNode(_), None) => OntologyId::anonymous(),
            (Subject::BlankNode(_), Some(_)) => {
                return Err(MappingError::Malformed("version IRI requires an ontology IRI").into());
            }
            (Subject::Iri(_), Some(_)) => {
                return Err(MappingError::Malformed("version IRI must be an IRI").into());
            }
            (Subject::Extension(never), _) => match *never {},
        })
    }

    /// Map a triple about the ontology resource other than its type triple.
    ///
    /// Returns `None` for a triple consumed by the ontology ID.
    /// `owl:imports` is an import, `owl:versionIRI` belongs to the ID, and a
    /// triple whose predicate is an annotation property (built-in or
    /// declared) is an ontology annotation with its `owl:Annotation`-reified
    /// nested annotations. Any other triple is read as an axiom.
    pub(crate) async fn header_triple(
        &mut self,
    ) -> Result<Option<DocumentItem>, ReadError<R::Error, D::Error>> {
        let main = self.main;
        let predicate = main.predicate();
        if predicate == name(OWL, "versionIRI") {
            return Ok(None);
        }
        if predicate == name(OWL, "imports") {
            self.budget.triple(main)?;
            let Term::Iri(target) = main.object() else {
                return Err(MappingError::Malformed("owl:imports requires an IRI").into());
            };
            return Ok(Some(DocumentItem::Header(HeaderItem::Import(
                target.clone(),
            ))));
        }
        if predicate != name(RDF, "type")
            && matches!(
                self.property_kind(predicate, crate::ExpectedProperty::Annotation)
                    .await,
                Ok(PropertyKind::Annotation)
            )
        {
            self.budget.triple(main)?;
            let annotation = self.attached_annotation(main, 1, &mut Vec::new()).await?;
            return Ok(Some(DocumentItem::Header(HeaderItem::Annotation(
                annotation,
            ))));
        }
        self.axiom()
            .await
            .map(|axiom| Some(DocumentItem::Axiom(Box::new(axiom))))
    }
}
