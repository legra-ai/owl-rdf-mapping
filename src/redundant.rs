//! Mapping §3.1.2 Table 5: triples that OWL 1 DL documents carry beside
//! the triple that matters, removed before the graph is parsed.
use crate::Row;
use crate::encode::{OWL, RDF, RDFS, iri, iri_ref, name};
use crate::{Limits, Pattern, RdfRead, ReadError, TripleCursor};
use rdf_structural_model::Term;

/// One `rdf:type` object that Table 5 removes when a companion is present.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RedundantType {
    /// `rdfs:Class` beside `owl:Class`, `rdfs:Datatype`, `owl:DataRange`
    /// or `owl:Restriction`.
    RdfsClass,
    /// `owl:Class` beside `owl:Restriction`.
    OwlClass,
    /// `rdf:Property` beside an OWL property type.
    RdfProperty,
    /// `rdf:List` on a node with `rdf:first` and `rdf:rest`.
    RdfList,
}

impl RedundantType {
    const ALL: [Self; 4] = [
        Self::RdfsClass,
        Self::OwlClass,
        Self::RdfProperty,
        Self::RdfList,
    ];

    fn class(self) -> (&'static str, &'static str) {
        match self {
            Self::RdfsClass => (RDFS, "Class"),
            Self::OwlClass => (OWL, "Class"),
            Self::RdfProperty => (RDF, "Property"),
            Self::RdfList => (RDF, "List"),
        }
    }

    /// The `rdf:type` objects any of which makes this type redundant.
    fn companion_types(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::RdfsClass => &[
                (OWL, "Class"),
                (RDFS, "Datatype"),
                (OWL, "DataRange"),
                (OWL, "Restriction"),
            ],
            Self::OwlClass => &[(OWL, "Restriction")],
            Self::RdfProperty => &[
                (OWL, "ObjectProperty"),
                (OWL, "FunctionalProperty"),
                (OWL, "InverseFunctionalProperty"),
                (OWL, "TransitiveProperty"),
                (OWL, "DatatypeProperty"),
                (OWL, "AnnotationProperty"),
                (OWL, "OntologyProperty"),
            ],
            Self::RdfList => &[],
        }
    }

    /// The redundant type `class` is, if Table 5 lists it.
    pub(crate) fn of(class: &Term) -> Option<Self> {
        let Term::Iri(class) = class else { return None };
        Self::ALL.into_iter().find(|kind| {
            let (namespace, local) = kind.class();
            class == name(namespace, local)
        })
    }

    /// The `rdf:type` objects any of which makes this type redundant;
    /// empty for `rdf:List`, which its `rdf:first`/`rdf:rest` edges decide.
    pub(crate) fn companions(self) -> impl Iterator<Item = Term> {
        self.companion_types()
            .iter()
            .map(|(namespace, local)| Term::Iri(iri(namespace, local)))
    }

    /// Remove the redundant `rdf:type` triples from one node's edge set.
    pub(crate) fn prune(rows: &mut Vec<Row<'_>>) {
        let typed = |rows: &[Row<'_>], class: &Term| {
            rows.iter()
                .any(|row| row.predicate() == name(RDF, "type") && row.object() == class)
        };
        let has = |rows: &[Row<'_>], local: &str| {
            rows.iter().any(|row| row.predicate() == name(RDF, local))
        };
        // bounded: at most the four Table 5 types.
        let redundant: Vec<Self> = Self::ALL
            .into_iter()
            .filter(|kind| {
                let (namespace, local) = kind.class();
                typed(rows, &Term::Iri(iri(namespace, local)))
                    && if *kind == Self::RdfList {
                        has(rows, "first") && has(rows, "rest")
                    } else {
                        kind.companions().any(|companion| typed(rows, &companion))
                    }
            })
            .collect();
        rows.retain(|row| {
            row.predicate() != name(RDF, "type")
                || !Self::of(row.object()).is_some_and(|kind| redundant.contains(&kind))
        });
    }

    /// Whether the main triple `x rdf:type T` is removed by Table 5: `x`
    /// also has a companion type that makes `T` redundant. Probes only;
    /// nothing is retained.
    pub(crate) async fn is_redundant<R: RdfRead, L>(
        graph: &R,
        limits: &Limits,
        triple: &Row<'_>,
    ) -> Result<bool, ReadError<R::Error, L>> {
        if triple.predicate() != name(RDF, "type") {
            return Ok(false);
        }
        let Some(kind) = Self::of(triple.object()) else {
            return Ok(false);
        };
        for companion in kind.companions() {
            let pattern = Pattern {
                subject: Some(triple.subject()),
                predicate: Some(iri_ref(RDF, "type")),
                object: Some(&companion),
            };
            let mut cursor = graph
                .query(pattern, limits.axiom_bytes.get())
                .await
                .map_err(ReadError::Access)?;
            if cursor.next().await.map_err(ReadError::Access)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
