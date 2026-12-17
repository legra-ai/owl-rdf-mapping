//! In-memory byte images that carry a BLAKE3 digest of their content as a
//! footer.
use super::VocabularyError;

/// Appends content to a buffer; [`Self::finish`] appends its digest.
pub(super) struct DigestWriter {
    // bounded: the image of one vocabulary table.
    bytes: Vec<u8>,
}

impl DigestWriter {
    pub(super) fn new() -> Self {
        Self { bytes: Vec::new() }
    }

    pub(super) fn write(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// The content followed by its digest.
    pub(super) fn finish(mut self) -> Vec<u8> {
        let digest = blake3::hash(&self.bytes);
        self.bytes.extend_from_slice(digest.as_bytes());
        self.bytes
    }
}

/// Reads the content of an image whose digest was checked first.
pub(super) struct DigestReader<'a> {
    bytes: &'a [u8],
}

impl<'a> DigestReader<'a> {
    /// Check the footer digest; the reader covers the content before it.
    pub(super) fn open(image: &'a [u8]) -> Result<Self, VocabularyError> {
        let body_len = image
            .len()
            .checked_sub(blake3::OUT_LEN)
            .ok_or(VocabularyError::Corrupt("truncated"))?;
        let (body, stored) = image.split_at(body_len);
        let stored: [u8; blake3::OUT_LEN] = stored
            .try_into()
            .map_err(|_| VocabularyError::Corrupt("digest"))?;
        if blake3::hash(body) != blake3::Hash::from_bytes(stored) {
            return Err(VocabularyError::Corrupt("digest mismatch"));
        }
        Ok(Self { bytes: body })
    }

    /// The next `len` content bytes.
    pub(super) fn take(&mut self, len: usize) -> Result<&'a [u8], VocabularyError> {
        if len > self.bytes.len() {
            return Err(VocabularyError::Corrupt("truncated"));
        }
        let (head, rest) = self.bytes.split_at(len);
        self.bytes = rest;
        Ok(head)
    }

    /// The next `N` content bytes.
    pub(super) fn array<const N: usize>(&mut self) -> Result<[u8; N], VocabularyError> {
        Ok(self.take(N)?.try_into().expect("N bytes taken"))
    }

    /// Whether every content byte was read.
    pub(super) fn is_done(&self) -> bool {
        self.bytes.is_empty()
    }
}
