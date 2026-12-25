use alloc::vec::Vec;

use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::KoalaBear;

use crate::hash::{DIGEST_ELEMENTS, Digest, PERMUTATION_WIDTH, PERMUTATION_WITNESS_COLUMNS};
use crate::schedule::{INPUT_NOTES, LIMB_BITS, OUTPUT_NOTES};

pub const VALUE_LIMBS: usize = 4;
pub const BINDING_ELEMENTS: usize = 16;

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

const LIMB_MASK: u64 = (1 << LIMB_BITS) - 1;

const _: () = assert!(VALUE_LIMBS * LIMB_BITS == u64::BITS as usize);

pub struct PublicStatement {
    pub root: Digest,
    pub nullifiers: [Digest; INPUT_NOTES],
    pub commitments: [Digest; OUTPUT_NOTES],
    pub deposit: u64,
    pub withdrawal: u64,
    pub asset: KoalaBear,
    pub binding: [u16; BINDING_ELEMENTS],
}

pub fn limbs(value: u64) -> [KoalaBear; VALUE_LIMBS] {
    core::array::from_fn(|index| KoalaBear::from_u32(((value >> (index * LIMB_BITS)) & LIMB_MASK) as u32))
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
}
