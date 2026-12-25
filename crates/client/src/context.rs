use core::fmt;

use sha2::{Digest as _, Sha256};
use sha3::Keccak256;
use spec::binding::{ADDRESS_BYTES, AddressText, HASH_BYTES, Hash};
use stellar_strkey::Strkey;

pub const POOL_TAG_BYTES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidAddress;

impl fmt::Display for InvalidAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("not a valid G or C address")
    }
}

impl std::error::Error for InvalidAddress {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct StellarAddress(AddressText);

impl StellarAddress {
    pub fn parse(text: &str) -> Result<Self, InvalidAddress> {
        match Strkey::from_string(text) {
            Ok(Strkey::PublicKeyEd25519(_) | Strkey::Contract(_)) => {
                text.as_bytes().try_into().map(Self).map_err(|_| InvalidAddress)
            }
            _ => Err(InvalidAddress),
        }
    }

    pub fn parse_contract(text: &str) -> Result<Self, InvalidAddress> {
        let address = Self::parse(text)?;
        if address.0[0] == b'C' {
            Ok(address)
        } else {
            Err(InvalidAddress)
        }
    }

    pub fn text(&self) -> &AddressText {
        &self.0
    }
}

impl fmt::Display for StellarAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|byte| fmt::Write::write_char(formatter, char::from(*byte)))
    }
}

impl fmt::Debug for StellarAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolContext {
    pub network: Hash,
    pub pool: StellarAddress,
    pub verifier: StellarAddress,
}

impl PoolContext {
    pub fn salt(&self) -> [u8; HASH_BYTES + ADDRESS_BYTES] {
        let mut salt = [0; HASH_BYTES + ADDRESS_BYTES];
        salt[..HASH_BYTES].copy_from_slice(&self.network);
        salt[HASH_BYTES..].copy_from_slice(self.pool.text());
        salt
    }

    pub fn tag(&self) -> [u8; POOL_TAG_BYTES] {
        let digest: Hash = Sha256::digest(self.salt()).into();
        core::array::from_fn(|index| digest[index])
    }
}

pub fn keccak(bytes: &[u8]) -> Hash {
    Keccak256::digest(bytes).into()
}
