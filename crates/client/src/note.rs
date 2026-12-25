use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_koala_bear::KoalaBear;
use spec::hash::Digest;
use spec::note::{self, DIGEST_BYTES, PRIVATE_ASSET, encode_digest};

use crate::keys::ViewingKey;
use crate::secret::SecretDigest;

pub type Encoded = [u8; DIGEST_BYTES];

pub fn asset_element(asset: u32) -> Option<KoalaBear> {
    (asset != PRIVATE_ASSET && asset < KoalaBear::ORDER_U32).then(|| KoalaBear::from_u32(asset))
}

pub fn commit(inner: &Digest, value: u64, asset: u32) -> Option<Digest> {
    asset_element(asset).map(|asset| note::commitment(inner, value, asset))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteSource {
    Deposit,
    Received,
    Change,
    Swap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedNote {
    pub asset: u32,
    pub value: u64,
    pub leaf_index: u32,
    pub commitment: Encoded,
    pub nullifier: Encoded,
    pub blinding: SecretDigest,
    pub source: NoteSource,
    pub created_ledger: u32,
    pub spent_ledger: Option<u32>,
}

pub(crate) struct Opening {
    pub asset: u32,
    pub value: u64,
    pub blinding: SecretDigest,
}

impl Opening {
    pub fn commitment(&self, owner: &Digest) -> Option<Digest> {
        commit(&note::inner(owner, &self.blinding.expose()), self.value, self.asset)
    }
}

pub(crate) fn nullify(viewing: &ViewingKey, commitment: &Digest) -> Encoded {
    encode_digest(&note::nullifier(&viewing.nullifier_key(), commitment))
}
