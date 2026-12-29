//! One node's retained edge set, and pure readers over it.
use std::hash::BuildHasher;

use crate::MappingError;
use crate::Row;
use crate::encode::iri;
use crate::encode::name;
use hashbrown::{DefaultHashBuilder, HashTable};
use owl_structural_model::Cardinality;
use rdf_structural_model::Term;

/// Rows without repetitions, in the order they came: RDF is a set, so a
/// triple that a store serves twice is not a second value.
#[derive(Default)]
pub(super) struct DistinctRows<'a> {
    // bounded: every row is charged to the budget of the axiom.
    rows: Vec<Row<'a>>,
    /// The places of `rows`, by hash; empty while there are few.
    places: HashTable<usize>,
    hasher: DefaultHashBuilder,
}

impl<'a> DistinctRows<'a> {
    /// Up to so many rows, comparing them all is faster than hashing.
    const FEW: usize = 16;

    pub(super) fn insert(&mut self, row: Row<'a>) {
        if self.rows.len() < Self::FEW {
            if !self.rows.contains(&row) {
                self.rows.push(row);
            }
            return;
        }
        let Self {
            rows,
            places,
            hasher,
        } = self;
        let hash = |row: &Row<'_>| hasher.hash_one((row.subject(), row.predicate(), row.object()));
        if places.is_empty() {
            for (place, row) in rows.iter().enumerate() {
                places.insert_unique(hash(row), place, |place| hash(&rows[*place]));
            }
        }
        if places
            .find(hash(&row), |place| rows[*place] == row)
            .is_none()
        {
            places.insert_unique(hash(&row), rows.len(), |place| hash(&rows[*place]));
            rows.push(row);
        }
    }

    pub(super) fn into_vec(self) -> Vec<Row<'a>> {
        self.rows
    }
}

pub(super) fn nonnegative_integer(term: &Term) -> Result<Cardinality, MappingError> {
    use xsd_datatypes::XsdNumericDatatype;
    let Term::Literal(literal) = term else {
        return Err(MappingError::Malformed(
            "cardinality requires a numeric literal",
        ));
    };
    let datatype = XsdNumericDatatype::try_from_iri(literal.metadata().datatype().as_str())
        .map_err(|_| MappingError::Unsupported("cardinality literal datatype"))?;
    let value = datatype
        .parse_lexical(literal.lexical())
        .map_err(|_| MappingError::Malformed("invalid numeric cardinality literal"))?;
    if !value.is_member_of(XsdNumericDatatype::NonNegativeInteger) {
        return Err(MappingError::Malformed(
            "cardinality value must be a nonnegative integer",
        ));
    }
    // The checked value is integral and in the decimal value space. Its
    // lexical sign (if negative) is therefore negative zero only.
    let digits = literal.lexical().trim_start_matches(['+', '-']);
    let whole = digits.split_once('.').map_or(digits, |parts| parts.0);
    Cardinality::try_new(if whole.is_empty() { "0" } else { whole })
        .map_err(|_| MappingError::Malformed("invalid cardinality digits"))
}

pub(crate) fn optional<'a>(
    rows: &'a [Row<'_>],
    ns: &str,
    p: &str,
) -> Result<Option<&'a Term>, MappingError> {
    let predicate = name(ns, p);
    let mut found = None;
    for row in rows.iter().filter(|t| t.predicate() == predicate) {
        if found.is_some_and(|v| v != row.object()) {
            return Err(MappingError::Ambiguous(iri(ns, p).to_string()));
        }
        found = Some(row.object());
    }
    Ok(found)
}
pub(crate) fn one<'a>(rows: &'a [Row<'_>], ns: &str, p: &str) -> Result<&'a Term, MappingError> {
    optional(rows, ns, p)?.ok_or(MappingError::Malformed("required mapping triple missing"))
}
pub(crate) fn allowed(rows: &[Row<'_>], predicates: &[(&str, &str)]) -> Result<(), MappingError> {
    for row in rows {
        if !predicates
            .iter()
            .any(|(ns, p)| row.predicate() == name(ns, p))
        {
            return Err(MappingError::Unsupported("predicate on structural node"));
        }
    }
    Ok(())
}
