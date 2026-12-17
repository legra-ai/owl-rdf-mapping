//! Failures of the index entry codec.

/// An index key could not be encoded or decoded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IndexCodecError {
    /// CBOR encoding failed.
    #[error("index key encoding failed: {0}")]
    Encode(String),
    /// CBOR decoding failed: the stored key is corrupt or of another format.
    #[error("index key decoding failed: {0}")]
    Decode(String),
}
