//! Literal enumerations: `owl:oneOf` data ranges (Mapping Tables 12, 14).
use super::{Decoder, allowed, one};
use crate::DeclarationLookup;
use crate::Row;
use crate::encode::{OWL, RDF, RDFS, iri};
use crate::{MappingError, RdfRead, ReadError};
use hashbrown::HashSet;
use owl_structural_model::DataRange;
use rdf_structural_model::{Literal, Term};

impl<R: RdfRead, D: DeclarationLookup> Decoder<'_, R, D> {
    /// The literal members of the RDF list `list`, each charged to the budget.
    pub(super) async fn literal_list(
        &mut self,
        list: &Term,
        depth: usize,
    ) -> Result<Vec<Literal>, ReadError<R::Error, D::Error>> {
        let mut tail = list.clone();
        // bounded: each list cell and its member are charged to the budget.
        let mut visited = HashSet::new();
        let mut values = Vec::new();
        while let Some(member) = self.next_list_member(&mut tail, &mut visited).await? {
            self.budget.node(depth + 1)?;
            let Term::Literal(literal) = member else {
                return Err(
                    MappingError::Malformed("data enumeration member must be literal").into(),
                );
            };
            crate::preflight::check_literal(&literal)?;
            values.push(literal);
        }
        Ok(values)
    }

    /// Table 14 (OWL 1 DL compatibility): an `owl:DataRange` node with
    /// `owl:oneOf` is `DataOneOf`, or `DataComplementOf(rdfs:Literal)` for
    /// an empty list.
    pub(super) async fn owl1_data_range(
        &mut self,
        rows: &[Row<'_>],
        depth: usize,
    ) -> Result<DataRange, ReadError<R::Error, D::Error>> {
        allowed(rows, &[(RDF, "type"), (OWL, "oneOf")])?;
        let list = one(rows, OWL, "oneOf")
            .map_err(|_| MappingError::Malformed("owl:DataRange requires owl:oneOf"))?;
        let values = self.literal_list(list, depth).await?;
        if values.is_empty() {
            return Ok(DataRange::data_complement_of(DataRange::datatype(iri(
                RDFS, "Literal",
            ))));
        }
        DataRange::data_one_of(values).map_err(|_| {
            MappingError::Malformed("data enumeration requires at least one literal").into()
        })
    }
}
