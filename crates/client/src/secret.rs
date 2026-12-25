use core::fmt;

use spec::hash::Digest;
use spec::note::{DIGEST_BYTES, EMPTY_LEAF, WIDE_DIGEST_BYTES, decode_digest, encode_digest, reduce_digest};
use zeroize::Zeroizing;

pub const SECRET_BYTES: usize = 32;

#[derive(Clone, PartialEq, Eq)]
pub struct SecretBytes(Zeroizing<[u8; SECRET_BYTES]>);

impl SecretBytes {
    pub fn new(bytes: [u8; SECRET_BYTES]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    pub fn expose(&self) -> &[u8; SECRET_BYTES] {
        &self.0
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretBytes(redacted)")
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SecretDigest(Zeroizing<[u8; DIGEST_BYTES]>);

impl SecretDigest {
    pub fn new(digest: &Digest) -> Self {
        Self(Zeroizing::new(encode_digest(digest)))
    }

    pub fn reduce(wide: &[u8; WIDE_DIGEST_BYTES]) -> Self {
        Self::new(&reduce_digest(wide))
    }

    pub fn from_canonical(bytes: &[u8; DIGEST_BYTES]) -> Option<Self> {
        decode_digest(bytes).ok().map(|_| Self(Zeroizing::new(*bytes)))
    }

    pub fn expose(&self) -> Digest {
        let decoded = decode_digest(&self.0);
        assert!(decoded.is_ok());
        decoded.unwrap_or(EMPTY_LEAF)
    }

    pub fn expose_bytes(&self) -> &[u8; DIGEST_BYTES] {
        &self.0
    }
}

impl fmt::Debug for SecretDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretDigest(redacted)")
    }
}
