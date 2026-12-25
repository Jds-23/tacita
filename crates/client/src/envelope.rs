use core::fmt;

use hpke::aead::ChaCha20Poly1305;
use hpke::kdf::HkdfSha256;
use hpke::kem::XWing;
use hpke::{Deserializable, Kem, OpModeR, OpModeS, Serializable, single_shot_open, single_shot_seal_with_rng};
use spec::binding::{ADDRESS_BYTES, HASH_BYTES};
use spec::note::DIGEST_BYTES;
use zeroize::Zeroizing;

use crate::address::{Address, EncryptionPrivateKey};
use crate::context::PoolContext;
use crate::random::Encapsulation;
use crate::secret::SecretDigest;

pub const MEMO_BYTES: usize = 36;
pub const PLAINTEXT_BYTES: usize = BLINDING_START + DIGEST_BYTES + MEMO_BYTES;
pub const ENCAPSULATION_BYTES: usize = 1120;
pub const ENVELOPE_BYTES: usize = ENCAPSULATION_BYTES + PLAINTEXT_BYTES + TAG_BYTES;

const TAG_BYTES: usize = 16;
const VERSION: u8 = 1;
const DOMAIN: &[u8; 14] = b"pqswap/note/v1";
const INFO_BYTES: usize = DOMAIN.len() + HASH_BYTES + ADDRESS_BYTES;
const ASSET_START: usize = 1;
const VALUE_START: usize = ASSET_START + 4;
const BLINDING_START: usize = VALUE_START + 8;
const MEMO_START: usize = BLINDING_START + DIGEST_BYTES;

const _: () = assert!(PLAINTEXT_BYTES == 81);
const _: () = assert!(ENVELOPE_BYTES == 1217);

pub type Memo = [u8; MEMO_BYTES];
type EncapsulatedKey = <XWing as Kem>::EncappedKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvelopeError {
    Length,
    Rejected,
    Version,
    Blinding,
    Seal,
    RandomnessUnavailable,
}

impl fmt::Display for EnvelopeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Length => "envelope has the wrong length",
            Self::Rejected => "envelope is not addressed to this key",
            Self::Version => "envelope version is unknown",
            Self::Blinding => "envelope blinding is not canonical",
            Self::Seal => "envelope could not be sealed",
            Self::RandomnessUnavailable => "operating system randomness is unavailable",
        })
    }
}

impl std::error::Error for EnvelopeError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotePlaintext {
    pub asset: u32,
    pub value: u64,
    pub blinding: SecretDigest,
    pub memo: Memo,
}

fn info(context: &PoolContext) -> [u8; INFO_BYTES] {
    let mut info = [0; INFO_BYTES];
    info[..DOMAIN.len()].copy_from_slice(DOMAIN);
    info[DOMAIN.len()..].copy_from_slice(&context.salt());
    info
}

impl NotePlaintext {
    pub fn encode(&self) -> Zeroizing<[u8; PLAINTEXT_BYTES]> {
        let mut bytes = Zeroizing::new([0; PLAINTEXT_BYTES]);
        bytes[0] = VERSION;
        bytes[ASSET_START..VALUE_START].copy_from_slice(&self.asset.to_be_bytes());
        bytes[VALUE_START..BLINDING_START].copy_from_slice(&self.value.to_be_bytes());
        bytes[BLINDING_START..MEMO_START].copy_from_slice(self.blinding.expose_bytes());
        bytes[MEMO_START..].copy_from_slice(&self.memo);
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, EnvelopeError> {
        let bytes: &[u8; PLAINTEXT_BYTES] = bytes.try_into().map_err(|_| EnvelopeError::Length)?;
        if bytes[0] != VERSION {
            return Err(EnvelopeError::Version);
        }
        let blinding = Zeroizing::new(core::array::from_fn(|index| bytes[BLINDING_START + index]));
        Ok(Self {
            asset: u32::from_be_bytes(core::array::from_fn(|index| bytes[ASSET_START + index])),
            value: u64::from_be_bytes(core::array::from_fn(|index| bytes[VALUE_START + index])),
            blinding: SecretDigest::from_canonical(&blinding).ok_or(EnvelopeError::Blinding)?,
            memo: core::array::from_fn(|index| bytes[MEMO_START + index]),
        })
    }
}

pub fn seal(
    context: &PoolContext,
    recipient: &Address,
    commitment: &[u8; DIGEST_BYTES],
    plaintext: &NotePlaintext,
) -> Result<Vec<u8>, EnvelopeError> {
    let mut random = Encapsulation::fresh().map_err(|_| EnvelopeError::RandomnessUnavailable)?;
    let (encapsulated, sealed) = single_shot_seal_with_rng::<ChaCha20Poly1305, HkdfSha256, XWing>(
        &OpModeS::Base,
        recipient.encryption(),
        &info(context),
        plaintext.encode().as_slice(),
        commitment,
        &mut random,
    )
    .map_err(|_| EnvelopeError::Seal)?;
    random.finish().map_err(|_| EnvelopeError::RandomnessUnavailable)?;
    let mut envelope = Vec::with_capacity(ENVELOPE_BYTES);
    envelope.extend_from_slice(&encapsulated.to_bytes());
    envelope.extend_from_slice(&sealed);
    assert!(envelope.len() == ENVELOPE_BYTES);
    Ok(envelope)
}

#[derive(Clone)]
pub struct Opener {
    key: EncryptionPrivateKey,
    info: [u8; INFO_BYTES],
}

impl Opener {
    pub(crate) fn new(context: &PoolContext, key: EncryptionPrivateKey) -> Self {
        Self {
            key,
            info: info(context),
        }
    }

    pub fn open(&self, commitment: &[u8; DIGEST_BYTES], envelope: &[u8]) -> Result<NotePlaintext, EnvelopeError> {
        if envelope.len() != ENVELOPE_BYTES {
            return Err(EnvelopeError::Length);
        }
        let (encapsulated, sealed) = envelope.split_at(ENCAPSULATION_BYTES);
        let encapsulated = EncapsulatedKey::from_bytes(encapsulated).map_err(|_| EnvelopeError::Rejected)?;
        let plaintext = single_shot_open::<ChaCha20Poly1305, HkdfSha256, XWing>(
            &OpModeR::Base,
            &self.key,
            &encapsulated,
            &self.info,
            sealed,
            commitment,
        )
        .map(Zeroizing::new)
        .map_err(|_| EnvelopeError::Rejected)?;
        NotePlaintext::decode(&plaintext)
    }
}
