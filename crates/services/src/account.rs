use core::fmt;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use ed25519_dalek::{Signer as _, SigningKey};
use hkdf::Hkdf;
use sha2::Sha256;
use stellar_strkey::ed25519;
use stellar_xdr::{AccountId, DecoratedSignature, PublicKey, ScAddress, Signature, SignatureHint, Uint256};
use zeroize::Zeroizing;

const KEY_BYTES: usize = 32;
const HINT_BYTES: usize = 4;
const CHANNEL_LABEL: &[u8] = b"pqswap/relayer/channel/v1";
const OWNER_ONLY: u32 = 0o600;
const OTHERS_MASK: u32 = 0o077;

#[derive(Debug)]
pub enum SecretError {
    File(std::io::Error),
    ReadableByOthers,
    Malformed,
    Randomness,
}

impl fmt::Display for SecretError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(error) => write!(formatter, "secret file: {error}"),
            Self::ReadableByOthers => formatter.write_str("secret file is readable by other users"),
            Self::Malformed => formatter.write_str("secret is not a Stellar secret key"),
            Self::Randomness => formatter.write_str("no OS randomness"),
        }
    }
}

impl std::error::Error for SecretError {}

pub struct Account {
    key: SigningKey,
}

impl Account {
    pub fn parse(text: &str) -> Result<Self, SecretError> {
        let ed25519::PrivateKey(seed) =
            ed25519::PrivateKey::from_string(text.trim()).map_err(|_| SecretError::Malformed)?;
        Ok(Self {
            key: SigningKey::from_bytes(&Zeroizing::new(seed)),
        })
    }

    pub fn load(path: &Path) -> Result<Self, SecretError> {
        let metadata = std::fs::metadata(path).map_err(SecretError::File)?;
        if metadata.permissions().mode() & OTHERS_MASK != 0 {
            return Err(SecretError::ReadableByOthers);
        }
        let text = Zeroizing::new(std::fs::read_to_string(path).map_err(SecretError::File)?);
        Self::parse(&text)
    }

    pub fn create(path: &Path) -> Result<Self, SecretError> {
        let mut seed = Zeroizing::new([0u8; KEY_BYTES]);
        getrandom::fill(seed.as_mut_slice()).map_err(|_| SecretError::Randomness)?;
        let text = Zeroizing::new(ed25519::PrivateKey(*seed).as_unredacted().to_string().to_string());
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(OWNER_ONLY)
            .open(path)
            .map_err(SecretError::File)?;
        file.write_all(text.as_bytes()).map_err(SecretError::File)?;
        file.sync_all().map_err(SecretError::File)?;
        Self::parse(&text)
    }

    pub fn channel(&self, index: u8) -> Self {
        let mut seed = Zeroizing::new([0u8; KEY_BYTES]);
        Hkdf::<Sha256>::new(Some(CHANNEL_LABEL), self.key.as_bytes())
            .expand(&[index], seed.as_mut_slice())
            .expect("a 32-byte output is within the HKDF limit");
        Self {
            key: SigningKey::from_bytes(&seed),
        }
    }

    pub fn public(&self) -> [u8; KEY_BYTES] {
        self.key.verifying_key().to_bytes()
    }

    pub fn id(&self) -> AccountId {
        AccountId(PublicKey::PublicKeyTypeEd25519(Uint256(self.public())))
    }

    pub fn address(&self) -> String {
        ScAddress::Account(self.id()).to_string()
    }

    pub fn sign(&self, hash: &[u8; KEY_BYTES]) -> DecoratedSignature {
        let public = self.public();
        let hint: [u8; HINT_BYTES] = core::array::from_fn(|index| public[KEY_BYTES - HINT_BYTES + index]);
        DecoratedSignature {
            hint: SignatureHint(hint),
            signature: Signature(
                self.key
                    .sign(hash)
                    .to_bytes()
                    .try_into()
                    .expect("an Ed25519 signature fits"),
            ),
        }
    }
}
