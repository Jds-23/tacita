use alloc::vec::Vec;
use core::ops::Range;

use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_koala_bear::KoalaBear;
use spec::binding::HASH_BYTES;
use spec::hash::{DIGEST_ELEMENTS, Digest, PERMUTATION_WIDTH, PERMUTATION_WITNESS_COLUMNS};
use spec::note::{ELEMENT_BYTES, LIMB_BITS, VALUE_LIMBS, limbs};

use crate::schedule::{INPUT_NOTES, OUTPUT_NOTES};

pub const BINDING_LIMB_BYTES: usize = 2;
pub const BINDING_ELEMENTS: usize = HASH_BYTES / BINDING_LIMB_BYTES;

pub const COLUMN_LEFT: usize = 0;
pub const COLUMN_RIGHT: usize = DIGEST_ELEMENTS;
pub const COLUMN_ROUNDS: usize = PERMUTATION_WIDTH;
pub const COLUMN_REGISTER: usize = COLUMN_ROUNDS + PERMUTATION_WITNESS_COLUMNS;
pub const COLUMN_DIRECTION: usize = COLUMN_REGISTER + DIGEST_ELEMENTS;
pub const COLUMN_DUMMY: usize = COLUMN_DIRECTION + 1;
pub const COLUMN_ASSET: usize = COLUMN_DUMMY + 1;
pub const COLUMN_BITS: usize = COLUMN_ASSET + 1;
pub const COLUMN_LIMBS: usize = COLUMN_BITS + VALUE_LIMBS;
pub const COLUMN_BALANCE: usize = COLUMN_LIMBS + VALUE_LIMBS;
pub const TRACE_COLUMNS: usize = COLUMN_BALANCE + VALUE_LIMBS;

pub const PUBLIC_ROOT: usize = 0;
pub const PUBLIC_NULLIFIERS: usize = PUBLIC_ROOT + DIGEST_ELEMENTS;
pub const PUBLIC_COMMITMENTS: usize = PUBLIC_NULLIFIERS + INPUT_NOTES * DIGEST_ELEMENTS;
pub const PUBLIC_DEPOSIT: usize = PUBLIC_COMMITMENTS + OUTPUT_NOTES * DIGEST_ELEMENTS;
pub const PUBLIC_WITHDRAWAL: usize = PUBLIC_DEPOSIT + VALUE_LIMBS;
pub const PUBLIC_ASSET: usize = PUBLIC_WITHDRAWAL + VALUE_LIMBS;
pub const PUBLIC_BINDING: usize = PUBLIC_ASSET + 1;
pub const PUBLIC_VALUES: usize = PUBLIC_BINDING + BINDING_ELEMENTS;
pub const PUBLIC_BYTES: usize = PUBLIC_VALUES * ELEMENT_BYTES;

pub const PUBLIC_LIMB_LIMIT: u32 = 1 << LIMB_BITS;
pub const PUBLIC_LIMB_RANGES: [Range<usize>; 3] = [
    PUBLIC_DEPOSIT..PUBLIC_WITHDRAWAL,
    PUBLIC_WITHDRAWAL..PUBLIC_ASSET,
    PUBLIC_BINDING..PUBLIC_VALUES,
];

const _: () = assert!(LIMB_BITS == BINDING_LIMB_BYTES * u8::BITS as usize);

pub fn limbs_in_range(public: &[KoalaBear; PUBLIC_VALUES]) -> bool {
    PUBLIC_LIMB_RANGES
        .into_iter()
        .flatten()
        .all(|index| public[index].as_canonical_u32() < PUBLIC_LIMB_LIMIT)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PublicStatement {
    pub root: Digest,
    pub nullifiers: [Digest; INPUT_NOTES],
    pub commitments: [Digest; OUTPUT_NOTES],
    pub deposit: u64,
    pub withdrawal: u64,
    pub asset: KoalaBear,
    pub binding: [u16; BINDING_ELEMENTS],
}

pub fn binding_limbs(binding: &[u8; HASH_BYTES]) -> [u16; BINDING_ELEMENTS] {
    core::array::from_fn(|index| {
        let start = index * BINDING_LIMB_BYTES;
        u16::from_be_bytes([binding[start], binding[start + 1]])
    })
}

impl PublicStatement {
    pub fn to_elements(&self) -> Vec<KoalaBear> {
        let mut elements = Vec::with_capacity(PUBLIC_VALUES);
        elements.extend_from_slice(&self.root);
        elements.extend(self.nullifiers.iter().flatten());
        elements.extend(self.commitments.iter().flatten());
        elements.extend_from_slice(&limbs(self.deposit));
        elements.extend_from_slice(&limbs(self.withdrawal));
        elements.push(self.asset);
        elements.extend(self.binding.iter().map(|limb| KoalaBear::from_u16(*limb)));
        assert_eq!(elements.len(), PUBLIC_VALUES);
        elements
    }

    pub fn to_bytes(&self) -> [u8; PUBLIC_BYTES] {
        let mut bytes = [0u8; PUBLIC_BYTES];
        for (chunk, element) in bytes.chunks_exact_mut(ELEMENT_BYTES).zip(self.to_elements()) {
            chunk.copy_from_slice(&element.as_canonical_u32().to_le_bytes());
        }
        bytes
    }
}
