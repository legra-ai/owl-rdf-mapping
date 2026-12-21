//! The canonical encoding of one triple: what its identity digests and
//! what the row log stores.
use std::io::Write;

use iri_rfc3987::Iri;
use rdf_structural_model::{Subject, Term, Triple};

use crate::Row;
use crate::index::IndexCodecError;

/// A triple as the CBOR items of its subject, predicate and object, one
/// after the other. Each item delimits itself, so the three in a row are
/// one unambiguous encoding: equal triples, and only equal triples, encode
/// alike.
#[derive(Debug, Default)]
pub(super) struct EncodedTriple(
    // bounded: one row, whose terms the backend holds to `max_term_bytes`.
    Vec<u8>,
);

impl EncodedTriple {
    /// Write the encoding of `row` into `sink`.
    pub(super) fn write(row: &Row<'_>, mut sink: impl Write) -> Result<(), IndexCodecError> {
        let failed = |error: ciborium::ser::Error<std::io::Error>| {
            IndexCodecError::Encode(error.to_string())
        };
        ciborium::into_writer(row.subject(), &mut sink).map_err(failed)?;
        ciborium::into_writer(row.predicate(), &mut sink).map_err(failed)?;
        ciborium::into_writer(row.object(), &mut sink).map_err(failed)
    }

    /// Encode `row` into this buffer, replacing what it held.
    pub(super) fn encode(&mut self, row: &Row<'_>) -> Result<(), IndexCodecError> {
        self.0.clear();
        Self::write(row, &mut self.0)
    }

    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The triple `bytes` encode.
    pub(super) fn decode(mut bytes: &[u8]) -> Result<Triple, IndexCodecError> {
        let failed =
            |error: ciborium::de::Error<std::io::Error>| IndexCodecError::Decode(error.to_string());
        let subject: Subject = ciborium::from_reader(&mut bytes).map_err(failed)?;
        let predicate: Iri<String> = ciborium::from_reader(&mut bytes).map_err(failed)?;
        let object: Term = ciborium::from_reader(&mut bytes).map_err(failed)?;
        if !bytes.is_empty() {
            return Err(IndexCodecError::Decode(
                "bytes after the object of a logged triple".to_owned(),
            ));
        }
        Ok(Triple::new(subject, predicate, object))
    }
}
