use core::fmt;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hpke::kem::XWing;
use hpke::{Deserializable, Kem, Serializable};
use sha2::{Digest as _, Sha256};
use spec::hash::Digest;
use spec::note::{DIGEST_BYTES, decode_digest, encode_digest};

use crate::keys::ViewingKey;

pub const PUBLIC_KEY_BYTES: usize = 1216;
pub const ADDRESS_BYTES: usize = DIGEST_BYTES + PUBLIC_KEY_BYTES;
pub const ADDRESS_ID_BYTES: usize = 32;

const DOMAIN: &[u8] = b"pqswap/address/v1";
const CHECKSUM_BYTES: usize = 8;
const TEXT_BYTES: usize = ADDRESS_BYTES + CHECKSUM_BYTES;

pub(crate) type EncryptionPublicKey = <XWing as Kem>::PublicKey;
pub(crate) type EncryptionPrivateKey = <XWing as Kem>::PrivateKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressError {
    Encoding,
    Length,
    Checksum,
    Owner,
    EncryptionKey,
}

impl fmt::Display for AddressError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Encoding => "address is not base64url text",
            Self::Length => "address has the wrong length",
            Self::Checksum => "address checksum does not match",
            Self::Owner => "address owner is not canonical",
            Self::EncryptionKey => "address encryption key is invalid",
        })
    }
}

impl std::error::Error for AddressError {}

#[derive(Clone, PartialEq, Eq)]
pub struct Address {
    owner: Digest,
    encryption: EncryptionPublicKey,
    id: [u8; ADDRESS_ID_BYTES],
}

impl fmt::Debug for Address {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Address({})", api::encoding::encode_hex(&self.id))
    }
}

fn identify(bytes: &[u8; ADDRESS_BYTES]) -> [u8; ADDRESS_ID_BYTES] {
    Sha256::new().chain_update(DOMAIN).chain_update(bytes).finalize().into()
}

fn serialize(owner: &Digest, encryption: &EncryptionPublicKey) -> [u8; ADDRESS_BYTES] {
    let mut bytes = [0; ADDRESS_BYTES];
    bytes[..DIGEST_BYTES].copy_from_slice(&encode_digest(owner));
    bytes[DIGEST_BYTES..].copy_from_slice(&encryption.to_bytes());
    bytes
}

pub(crate) fn decryption_key(viewing: &ViewingKey) -> EncryptionPrivateKey {
    let key = EncryptionPrivateKey::from_bytes(viewing.encryption().expose());
    assert!(key.is_ok());
    key.unwrap_or_else(|_| unreachable!())
}

impl Address {
    pub fn derive(viewing: &ViewingKey) -> Self {
        let owner = viewing.owner();
        let encryption = XWing::sk_to_pk(&decryption_key(viewing));
        let id = identify(&serialize(&owner, &encryption));
        Self { owner, encryption, id }
    }

    pub fn owner(&self) -> &Digest {
        &self.owner
    }

    pub(crate) fn encryption(&self) -> &EncryptionPublicKey {
        &self.encryption
    }

    pub fn id(&self) -> &[u8; ADDRESS_ID_BYTES] {
        &self.id
    }

    pub fn to_bytes(&self) -> [u8; ADDRESS_BYTES] {
        serialize(&self.owner, &self.encryption)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, AddressError> {
        let bytes: &[u8; ADDRESS_BYTES] = bytes.try_into().map_err(|_| AddressError::Length)?;
        let mut owner = [0; DIGEST_BYTES];
        owner.copy_from_slice(&bytes[..DIGEST_BYTES]);
        let owner = decode_digest(&owner).map_err(|_| AddressError::Owner)?;
        let encryption =
            EncryptionPublicKey::from_bytes(&bytes[DIGEST_BYTES..]).map_err(|_| AddressError::EncryptionKey)?;
        Ok(Self {
            owner,
            encryption,
            id: identify(bytes),
        })
    }

    pub fn to_text(&self) -> String {
        let mut bytes = [0; TEXT_BYTES];
        bytes[..ADDRESS_BYTES].copy_from_slice(&self.to_bytes());
        bytes[ADDRESS_BYTES..].copy_from_slice(&self.id[..CHECKSUM_BYTES]);
        URL_SAFE_NO_PAD.encode(bytes)
    }

    pub fn from_text(text: &str) -> Result<Self, AddressError> {
        let bytes = URL_SAFE_NO_PAD
            .decode(text.trim())
            .map_err(|_| AddressError::Encoding)?;
        if bytes.len() != TEXT_BYTES {
            return Err(AddressError::Length);
        }
        let (body, checksum) = bytes.split_at(ADDRESS_BYTES);
        let body: &[u8; ADDRESS_BYTES] = body.try_into().map_err(|_| AddressError::Length)?;
        if identify(body)[..CHECKSUM_BYTES] != *checksum {
            return Err(AddressError::Checksum);
        }
        Self::from_bytes(body)
    }
}
