use std::path::Path;

use anyhow::{Context, Result, anyhow, bail, ensure};
use api::encoding::{decode_hex, decode_hex_array, encode_hex};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use client::keys::{SEED_BYTES, Seed};
use client::pending::{Hold, Pending};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::files::{Home, read_secret};

const FILE: &str = "vault.json";
const FORMAT: &str = "tacita-vault-v1/argon2id-64MiB-t3-p4/chacha20poly1305";
const MEMORY_KIB: u32 = 64 * 1024;
const ITERATIONS: u32 = 3;
const LANES: u32 = 4;
const KEY_BYTES: usize = 32;
const SALT_BYTES: usize = 16;
const NONCE_BYTES: usize = 12;
const MINIMUM_PASSPHRASE: usize = 10;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sealed {
    format: String,
    salt: String,
    nonce: String,
    ciphertext: String,
}

#[derive(Serialize, Deserialize)]
struct Record {
    #[serde(default)]
    file: String,
    #[serde(flatten)]
    pending: Pending,
}

pub struct Vault {
    key: Zeroizing<[u8; KEY_BYTES]>,
    salt: [u8; SALT_BYTES],
    pub seed: Seed,
    pub pending: Pending,
    pub is_restored: bool,
}

fn random<const LENGTH: usize>() -> Result<Zeroizing<[u8; LENGTH]>> {
    let mut bytes = Zeroizing::new([0; LENGTH]);
    getrandom::fill(bytes.as_mut_slice()).map_err(|error| anyhow!("no system randomness: {error}"))?;
    Ok(bytes)
}

pub fn random_seed() -> Result<Seed> {
    Ok(Seed::new(*random::<SEED_BYTES>()?))
}

fn stretch(passphrase: &str, salt: &[u8; SALT_BYTES]) -> Result<Zeroizing<[u8; KEY_BYTES]>> {
    let parameters = Params::new(MEMORY_KIB, ITERATIONS, LANES, Some(KEY_BYTES)).map_err(|error| anyhow!("{error}"))?;
    let mut key = Zeroizing::new([0; KEY_BYTES]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, parameters)
        .hash_password_into(passphrase.as_bytes(), salt, key.as_mut_slice())
        .map_err(|error| anyhow!("{error}"))?;
    Ok(key)
}

fn associated(salt: &[u8; SALT_BYTES]) -> Vec<u8> {
    [FORMAT.as_bytes(), salt].concat()
}

pub fn passphrase(file: Option<&Path>, is_new: bool) -> Result<Zeroizing<String>> {
    let text = match file {
        Some(path) => read_secret(path)?,
        None => {
            let text = Zeroizing::new(rpassword::prompt_password("Passphrase: ")?);
            if is_new {
                let repeated = Zeroizing::new(rpassword::prompt_password("Repeat passphrase: ")?);
                ensure!(*text == *repeated, "passphrases differ");
            }
            text
        }
    };
    ensure!(
        !is_new || text.chars().count() >= MINIMUM_PASSPHRASE,
        "use a passphrase of at least {MINIMUM_PASSPHRASE} characters"
    );
    Ok(text)
}

impl Vault {
    pub fn exists(home: &Home) -> Result<bool> {
        Ok(home.read(FILE)?.is_some())
    }

    pub fn create(home: &Home, seed: Seed, passphrase: &str, is_restored: bool) -> Result<Self> {
        ensure!(!Self::exists(home)?, "this directory already holds a wallet");
        let salt = *random()?;
        let vault = Self {
            key: stretch(passphrase, &salt)?,
            salt,
            seed,
            pending: Pending {
                hold: if is_restored { Hold::Undated } else { Hold::Clear },
                ..Pending::default()
            },
            is_restored,
        };
        vault.save(home)?;
        Ok(vault)
    }

    pub fn save(&self, home: &Home) -> Result<()> {
        home.write_identified(FILE, |file| self.seal(file))
    }

    fn seal(&self, file: &str) -> Result<Vec<u8>> {
        let nonce: [u8; NONCE_BYTES] = *random()?;
        let pending = serde_json::to_vec(&Record {
            file: file.to_owned(),
            pending: self.pending.clone(),
        })?;
        let mut plaintext = Zeroizing::new(Vec::with_capacity(SEED_BYTES + pending.len()));
        plaintext.extend_from_slice(self.seed.expose());
        plaintext.extend_from_slice(&pending);
        let payload = Payload {
            msg: &plaintext,
            aad: &associated(&self.salt),
        };
        let ciphertext = ChaCha20Poly1305::new_from_slice(self.key.as_slice())
            .map_err(|_| anyhow!("wrong key length"))?
            .encrypt(&Nonce::from(nonce), payload)
            .map_err(|_| anyhow!("cannot encrypt the wallet"))?;
        let sealed = Sealed {
            format: FORMAT.to_owned(),
            salt: encode_hex(&self.salt),
            nonce: encode_hex(&nonce),
            ciphertext: encode_hex(&ciphertext),
        };
        Ok(serde_json::to_vec_pretty(&sealed)?)
    }

    pub fn open(home: &Home, passphrase: &str) -> Result<Self> {
        let bytes = home.read(FILE)?.context("no wallet here, run init or recover first")?;
        let sealed: Sealed = serde_json::from_slice(&bytes).context("wallet file is damaged")?;
        if sealed.format != FORMAT {
            bail!("wallet file has an unknown format");
        }
        let salt = decode_hex_array(&sealed.salt)?;
        let nonce: [u8; NONCE_BYTES] = decode_hex_array(&sealed.nonce)?;
        let ciphertext = decode_hex(&sealed.ciphertext)?;
        let key = stretch(passphrase, &salt)?;
        let payload = Payload {
            msg: &ciphertext,
            aad: &associated(&salt),
        };
        let plaintext = ChaCha20Poly1305::new_from_slice(key.as_slice())
            .map_err(|_| anyhow!("wrong key length"))?
            .decrypt(&Nonce::from(nonce), payload)
            .map(Zeroizing::new)
            .map_err(|_| anyhow!("wrong passphrase or damaged wallet file"))?;
        let (seed, pending) = plaintext
            .split_first_chunk::<SEED_BYTES>()
            .context("wallet file is damaged")?;
        let record: Record = serde_json::from_slice(pending).context("wallet file is damaged")?;
        Ok(Self {
            key,
            salt,
            seed: Seed::new(*seed),
            is_restored: record.pending.hold == Hold::Undated || record.file != home.identity(FILE)?,
            pending: record.pending,
        })
    }
}
