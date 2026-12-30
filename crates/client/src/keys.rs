use core::fmt;

use bech32::primitives::decode::CheckedHrpstring;
use bech32::{Bech32m, Hrp};
use hkdf::Hkdf;
use sha2::Sha256;
use spec::binding::Hash;
use spec::hash::Digest;
use spec::note::{self, DIGEST_BYTES, WIDE_DIGEST_BYTES};
use zeroize::{Zeroize, Zeroizing};

use crate::context::{POOL_TAG_BYTES, PoolContext};
use crate::secret::{SECRET_BYTES, SecretBytes, SecretDigest};

pub const SEED_BYTES: usize = SECRET_BYTES;
pub const DEPOSIT_GAP_LIMIT: u32 = 256;

const SEED_PREFIX: Hrp = Hrp::parse_unchecked("pqseed");
const VIEWING_PREFIX: Hrp = Hrp::parse_unchecked("pqview");
const VIEWING_BYTES: usize = POOL_TAG_BYTES + 2 * DIGEST_BYTES + 2 * SECRET_BYTES;

const LABEL_SPEND: &[u8] = b"spend";
const LABEL_NULLIFIER: &[u8] = b"nullifier";
const LABEL_BLINDING: &[u8] = b"blinding";
const LABEL_ENCRYPTION: &[u8] = b"encryption";
const LABEL_DEPOSIT: &[u8] = b"deposit";
const LABEL_ACCOUNT: &[u8] = b"account";
const LABEL_PUBLIC_ACCOUNT: &[u8] = b"public account";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyError {
    Encoding,
    Length,
    WrongPool,
}

impl fmt::Display for KeyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Encoding => "key text is mistyped or damaged",
            Self::Length => "key text has the wrong length",
            Self::WrongPool => "viewing key belongs to another pool",
        })
    }
}

impl std::error::Error for KeyError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OutputLabel {
    Transfer,
    Withdraw,
    Swap,
}

impl OutputLabel {
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Transfer => b"transfer",
            Self::Withdraw => b"withdraw",
            Self::Swap => b"swap",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seed(SecretBytes);

fn encode_text(prefix: Hrp, bytes: &[u8]) -> Zeroizing<String> {
    let encoded = bech32::encode::<Bech32m>(prefix, bytes);
    assert!(encoded.is_ok());
    Zeroizing::new(encoded.unwrap_or_default())
}

fn decode_text<const LENGTH: usize>(prefix: Hrp, text: &str) -> Result<Zeroizing<[u8; LENGTH]>, KeyError> {
    let checked = CheckedHrpstring::new::<Bech32m>(text.trim()).map_err(|_| KeyError::Encoding)?;
    if checked.hrp() != prefix {
        return Err(KeyError::Encoding);
    }
    let mut bytes = Zeroizing::new([0u8; LENGTH]);
    let mut count = 0;
    for byte in checked.byte_iter() {
        *bytes.get_mut(count).ok_or(KeyError::Length)? = byte;
        count += 1;
    }
    if count == LENGTH {
        Ok(bytes)
    } else {
        Err(KeyError::Length)
    }
}

impl Seed {
    pub fn new(bytes: [u8; SEED_BYTES]) -> Self {
        Self(SecretBytes::new(bytes))
    }

    pub fn expose(&self) -> &[u8; SEED_BYTES] {
        self.0.expose()
    }

    pub fn to_text(&self) -> Zeroizing<String> {
        encode_text(SEED_PREFIX, self.expose())
    }

    pub fn from_text(text: &str) -> Result<Self, KeyError> {
        decode_text::<SEED_BYTES>(SEED_PREFIX, text).map(|bytes| Self::new(*bytes))
    }
}

fn expand(derivation: &Hkdf<Sha256>, info: &[&[u8]], output: &mut [u8]) {
    assert!(derivation.expand_multi_info(info, output).is_ok());
}

fn expand_digest(derivation: &Hkdf<Sha256>, info: &[&[u8]]) -> SecretDigest {
    let mut wide = Zeroizing::new([0u8; WIDE_DIGEST_BYTES]);
    expand(derivation, info, wide.as_mut_slice());
    SecretDigest::reduce(&wide)
}

fn expand_bytes(derivation: &Hkdf<Sha256>, info: &[&[u8]]) -> SecretBytes {
    let mut bytes = Zeroizing::new([0u8; SECRET_BYTES]);
    expand(derivation, info, bytes.as_mut_slice());
    SecretBytes::new(*bytes)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRoot(SecretBytes);

impl AccountRoot {
    pub fn derive(seed: &Seed, network: &Hash) -> Self {
        let derivation = Hkdf::<Sha256>::new(Some(network), seed.expose());
        Self(expand_bytes(&derivation, &[LABEL_ACCOUNT]))
    }

    pub fn secret(&self, index: u32) -> SecretBytes {
        let derivation = Hkdf::<Sha256>::from_prk(self.0.expose());
        assert!(derivation.is_ok());
        derivation
            .map(|derivation| expand_bytes(&derivation, &[&index.to_be_bytes()]))
            .unwrap_or_else(|_| unreachable!())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicAccount(SecretBytes);

impl PublicAccount {
    pub fn derive(seed: &Seed, network: &Hash) -> Self {
        let derivation = Hkdf::<Sha256>::new(Some(network), seed.expose());
        Self(expand_bytes(&derivation, &[LABEL_PUBLIC_ACCOUNT]))
    }

    pub fn secret(&self) -> &SecretBytes {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpendKey(SecretDigest);

impl SpendKey {
    pub fn expose(&self) -> Digest {
        self.0.expose()
    }

    pub fn authority(&self) -> Digest {
        note::authority(&self.expose())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewingKey {
    authority: SecretDigest,
    nullifier_key: SecretDigest,
    blinding: SecretBytes,
    encryption: SecretBytes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keys {
    pub spend: SpendKey,
    pub viewing: ViewingKey,
}

impl Keys {
    pub fn derive(seed: &Seed, context: &PoolContext) -> Self {
        let derivation = Hkdf::<Sha256>::new(Some(&context.salt()), seed.expose());
        let spend = SpendKey(expand_digest(&derivation, &[LABEL_SPEND]));
        let viewing = ViewingKey {
            authority: SecretDigest::new(&spend.authority()),
            nullifier_key: expand_digest(&derivation, &[LABEL_NULLIFIER]),
            blinding: expand_bytes(&derivation, &[LABEL_BLINDING]),
            encryption: expand_bytes(&derivation, &[LABEL_ENCRYPTION]),
        };
        Self { spend, viewing }
    }
}

impl ViewingKey {
    pub fn authority(&self) -> Digest {
        self.authority.expose()
    }

    pub fn nullifier_key(&self) -> Digest {
        self.nullifier_key.expose()
    }

    pub fn owner(&self) -> Digest {
        note::owner(&self.authority(), &self.nullifier_key())
    }

    pub(crate) fn encryption(&self) -> &SecretBytes {
        &self.encryption
    }

    fn blinding(&self, info: &[&[u8]]) -> SecretDigest {
        let derivation = Hkdf::<Sha256>::from_prk(self.blinding.expose());
        assert!(derivation.is_ok());
        derivation
            .map(|derivation| expand_digest(&derivation, info))
            .unwrap_or_else(|_| unreachable!())
    }

    pub fn deposit_blinding(&self, counter: u32) -> SecretDigest {
        self.blinding(&[LABEL_DEPOSIT, &counter.to_be_bytes()])
    }

    pub fn output_blinding(
        &self,
        label: OutputLabel,
        first_nullifier: &[u8; DIGEST_BYTES],
        output_index: u8,
    ) -> SecretDigest {
        self.blinding(&[label.bytes(), first_nullifier, &[output_index]])
    }

    pub fn to_text(&self, context: &PoolContext) -> Zeroizing<String> {
        let mut bytes = Zeroizing::new([0u8; VIEWING_BYTES]);
        let tag = context.tag();
        let parts: [&[u8]; 5] = [
            &tag,
            self.authority.expose_bytes(),
            self.nullifier_key.expose_bytes(),
            self.blinding.expose(),
            self.encryption.expose(),
        ];
        let mut position = 0;
        for part in parts {
            bytes[position..position + part.len()].copy_from_slice(part);
            position += part.len();
        }
        assert!(position == VIEWING_BYTES);
        encode_text(VIEWING_PREFIX, bytes.as_slice())
    }

    pub fn from_text(text: &str, context: &PoolContext) -> Result<Self, KeyError> {
        let bytes = decode_text::<VIEWING_BYTES>(VIEWING_PREFIX, text)?;
        if bytes[..POOL_TAG_BYTES] != context.tag() {
            return Err(KeyError::WrongPool);
        }
        let mut part = [0u8; SECRET_BYTES];
        let mut take = |index: usize| {
            let start = POOL_TAG_BYTES + index * SECRET_BYTES;
            part.copy_from_slice(&bytes[start..start + SECRET_BYTES]);
            Zeroizing::new(part)
        };
        let [authority, nullifier_key, blinding, encryption] = [take(0), take(1), take(2), take(3)];
        part.zeroize();
        Ok(Self {
            authority: SecretDigest::from_canonical(&authority).ok_or(KeyError::Encoding)?,
            nullifier_key: SecretDigest::from_canonical(&nullifier_key).ok_or(KeyError::Encoding)?,
            blinding: SecretBytes::new(*blinding),
            encryption: SecretBytes::new(*encryption),
        })
    }
}
