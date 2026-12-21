//! The identity a consumed mark is kept under when a graph has no entry
//! numbers.
use serde::{Deserialize, Serialize};

use super::encoded::EncodedTriple;
use crate::Row;
use crate::index::IndexCodecError;

/// The BLAKE3 digest of one triple's canonical encoding: 32 bytes that
/// stand for the triple wherever a consumed mark is stored or compared.
///
/// Equal triples have equal identities. Two different triples have the
/// same identity only if BLAKE3 collides on 256 bits, which is treated as
/// impossible, as everywhere content is addressed by its digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TripleIdentity(#[serde(with = "serde_bytes")] [u8; 32]);

impl TripleIdentity {
    /// Separates these digests from every other use of BLAKE3.
    const CONTEXT: &'static str = "owl-rdf-mapping 2026-12-21 consumed triple identity";

    /// The identity of the triple `row` states.
    ///
    /// # Errors
    /// Returns [`IndexCodecError::Encode`] when a term fails to encode.
    pub fn of(row: &Row<'_>) -> Result<Self, IndexCodecError> {
        let mut hasher = blake3::Hasher::new_derive_key(Self::CONTEXT);
        EncodedTriple::write(row, &mut hasher)?;
        Ok(Self(*hasher.finalize().as_bytes()))
    }

    /// The identity of the triple whose canonical encoding is `encoded`.
    pub(super) fn of_encoded(encoded: &EncodedTriple) -> Self {
        Self(blake3::derive_key(Self::CONTEXT, encoded.as_bytes()))
    }

    /// The digest bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}
