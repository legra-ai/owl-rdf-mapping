//! Byte streams that carry a BLAKE3 digest of their content as a footer.
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::VocabularyError;

/// Writes content and hashes it; [`Self::finish`] appends the digest.
pub(super) struct DigestWriter<W> {
    inner: W,
    hasher: blake3::Hasher,
    written: u64,
}

impl<W: AsyncWrite + Unpin> DigestWriter<W> {
    pub(super) fn new(inner: W) -> Self {
        Self {
            inner,
            hasher: blake3::Hasher::new(),
            written: 0,
        }
    }

    pub(super) async fn write(&mut self, bytes: &[u8]) -> Result<(), VocabularyError> {
        self.hasher.update(bytes);
        self.written += bytes.len() as u64;
        self.inner
            .write_all(bytes)
            .await
            .map_err(VocabularyError::Write)
    }

    /// Append the digest and flush; the bytes written, digest included.
    pub(super) async fn finish(mut self) -> Result<u64, VocabularyError> {
        let digest = self.hasher.finalize();
        self.inner
            .write_all(digest.as_bytes())
            .await
            .map_err(VocabularyError::Write)?;
        self.inner.flush().await.map_err(VocabularyError::Write)?;
        Ok(self.written + digest.as_bytes().len() as u64)
    }
}

/// Reads content and hashes it; [`Self::verify`] checks the footer.
pub(super) struct DigestReader<R> {
    inner: R,
    hasher: blake3::Hasher,
}

impl<R: AsyncRead + Unpin> DigestReader<R> {
    pub(super) fn new(inner: R) -> Self {
        Self {
            inner,
            hasher: blake3::Hasher::new(),
        }
    }

    pub(super) async fn read(&mut self, buffer: &mut [u8]) -> Result<(), VocabularyError> {
        self.inner
            .read_exact(buffer)
            .await
            .map_err(VocabularyError::Read)?;
        self.hasher.update(buffer);
        Ok(())
    }

    /// Check that the digest of everything read follows, and nothing after it.
    pub(super) async fn verify(mut self) -> Result<(), VocabularyError> {
        let mut stored = [0; blake3::OUT_LEN];
        self.inner
            .read_exact(&mut stored)
            .await
            .map_err(VocabularyError::Read)?;
        if self.hasher.finalize() != blake3::Hash::from_bytes(stored) {
            return Err(VocabularyError::Corrupt("digest mismatch"));
        }
        let mut trailing = [0; 1];
        match self.inner.read(&mut trailing).await {
            Ok(0) => Ok(()),
            Ok(_) => Err(VocabularyError::Corrupt("bytes after the digest")),
            Err(error) => Err(VocabularyError::Read(error)),
        }
    }
}
