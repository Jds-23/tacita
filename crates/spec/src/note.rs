use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_koala_bear::KoalaBear;

use crate::hash::{
    DIGEST_ELEMENTS, Digest, TAG_AUTHORITY, TAG_COMMITMENT, TAG_NULLIFIER, TAG_OWNER, compress, initial_value,
};

pub const TREE_DEPTH: usize = 32;
pub const LIMB_BITS: usize = 16;
pub const VALUE_LIMBS: usize = 4;
pub const ELEMENT_BYTES: usize = 4;
pub const DIGEST_BYTES: usize = DIGEST_ELEMENTS * ELEMENT_BYTES;
pub const WIDE_ELEMENT_BYTES: usize = 8;
pub const WIDE_DIGEST_BYTES: usize = DIGEST_ELEMENTS * WIDE_ELEMENT_BYTES;
pub const PRIVATE_ASSET: u32 = 0;
pub const EMPTY_LEAF: Digest = [KoalaBear::ZERO; DIGEST_ELEMENTS];

const LIMB_MASK: u64 = (1 << LIMB_BITS) - 1;

const _: () = assert!(VALUE_LIMBS * LIMB_BITS == u64::BITS as usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodingError {
    NonCanonicalElement,
}

pub fn limbs(value: u64) -> [KoalaBear; VALUE_LIMBS] {
    core::array::from_fn(|index| KoalaBear::from_u32(((value >> (index * LIMB_BITS)) & LIMB_MASK) as u32))
}

pub fn authority(spend_key: &Digest) -> Digest {
    compress(&initial_value(TAG_AUTHORITY), spend_key)
}

pub fn owner(authority: &Digest, nullifier_key: &Digest) -> Digest {
    let bound = compress(&initial_value(TAG_OWNER), authority);
    compress(&bound, nullifier_key)
}

pub fn inner(owner: &Digest, blinding: &Digest) -> Digest {
    let owned = compress(&initial_value(TAG_COMMITMENT), owner);
    compress(&owned, blinding)
}

pub fn value_block(value: u64, asset: KoalaBear) -> Digest {
    let mut block = [KoalaBear::ZERO; DIGEST_ELEMENTS];
    block[..VALUE_LIMBS].copy_from_slice(&limbs(value));
    block[VALUE_LIMBS] = asset;
    block
}

pub fn commitment(inner: &Digest, value: u64, asset: KoalaBear) -> Digest {
    compress(inner, &value_block(value, asset))
}

pub fn nullifier(nullifier_key: &Digest, commitment: &Digest) -> Digest {
    let keyed = compress(&initial_value(TAG_NULLIFIER), nullifier_key);
    compress(&keyed, commitment)
}

pub fn node(left: &Digest, right: &Digest) -> Digest {
    compress(left, right)
}

pub fn encode_digest(digest: &Digest) -> [u8; DIGEST_BYTES] {
    let mut bytes = [0u8; DIGEST_BYTES];
    for (chunk, element) in bytes.chunks_exact_mut(ELEMENT_BYTES).zip(digest) {
        chunk.copy_from_slice(&element.as_canonical_u32().to_le_bytes());
    }
    bytes
}

pub fn decode_digest(bytes: &[u8; DIGEST_BYTES]) -> Result<Digest, EncodingError> {
    let mut digest = EMPTY_LEAF;
    for (element, chunk) in digest.iter_mut().zip(bytes.chunks_exact(ELEMENT_BYTES)) {
        let mut word = [0u8; ELEMENT_BYTES];
        word.copy_from_slice(chunk);
        let value = u32::from_le_bytes(word);
        if value >= KoalaBear::ORDER_U32 {
            return Err(EncodingError::NonCanonicalElement);
        }
        *element = KoalaBear::from_u32(value);
    }
    Ok(digest)
}

pub fn reduce_digest(bytes: &[u8; WIDE_DIGEST_BYTES]) -> Digest {
    let mut digest = EMPTY_LEAF;
    for (element, chunk) in digest.iter_mut().zip(bytes.chunks_exact(WIDE_ELEMENT_BYTES)) {
        let mut word = [0u8; WIDE_ELEMENT_BYTES];
        word.copy_from_slice(chunk);
        *element = KoalaBear::from_u64(u64::from_le_bytes(word));
    }
    digest
}
