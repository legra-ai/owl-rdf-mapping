//! Pure readers over one node's retained edge set.
use crate::MappingError;
use crate::Row;
use crate::encode::iri;
use crate::encode::name;
use owl_structural_model::Cardinality;
use rdf_structural_model::Term;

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
