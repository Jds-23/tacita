use alloc::vec;
use alloc::vec::Vec;

use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_koala_bear::KoalaBear;
use p3_matrix::dense::RowMajorMatrix;

use crate::air::{CARRIES, CARRY_BITS, CARRY_OFFSET};
use crate::hash::{
    DIGEST_ELEMENTS, Digest, TAG_COMMITMENT, TAG_NULLIFIER, TAG_OWNER, compress, initial_value, join, permute_recorded,
};
use crate::layout::*;
use crate::schedule::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WitnessError {
    AssetMismatch,
    BalanceMismatch,
    RootMismatch,
}

#[derive(Clone, Copy)]
pub struct Note {
    pub owner: Digest,
    pub value: u64,
    pub asset: KoalaBear,
    pub blinding: Digest,
}

#[derive(Clone)]
pub struct Spend {
    pub key: Digest,
    pub value: u64,
    pub blinding: Digest,
    pub leaf_index: u32,
    pub siblings: [Digest; TREE_DEPTH],
    pub dummy: bool,
}

pub struct SpendWitness {
    pub asset: KoalaBear,
    pub inputs: [Spend; INPUT_NOTES],
    pub outputs: [Note; OUTPUT_NOTES],
}

const _: () = assert!(TREE_DEPTH <= u32::BITS as usize);

pub fn owner(key: &Digest) -> Digest {
    compress(&initial_value(TAG_OWNER), key)
}

pub fn value_block(value: u64, asset: KoalaBear) -> Digest {
    let mut block = [KoalaBear::ZERO; DIGEST_ELEMENTS];
    block[..VALUE_LIMBS].copy_from_slice(&limbs(value));
    block[VALUE_LIMBS] = asset;
    block
}

impl Note {
    pub fn commitment(&self) -> Digest {
        let owned = compress(&initial_value(TAG_COMMITMENT), &self.owner);
        let valued = compress(&owned, &value_block(self.value, self.asset));
        compress(&valued, &self.blinding)
    }
}

pub fn nullifier(key: &Digest, commitment: &Digest) -> Digest {
    compress(&compress(&initial_value(TAG_NULLIFIER), key), commitment)
}

impl Spend {
    pub fn note(&self, asset: KoalaBear) -> Note {
        Note {
            owner: owner(&self.key),
            value: self.value,
            asset,
            blinding: self.blinding,
        }
    }

    fn is_right(&self, level: usize) -> bool {
        (self.leaf_index >> level) & 1 == 1
    }

    pub fn root(&self, asset: KoalaBear) -> Digest {
        let mut digest = self.note(asset).commitment();
        for (level, sibling) in self.siblings.iter().enumerate() {
            digest = if self.is_right(level) {
                compress(sibling, &digest)
            } else {
                compress(&digest, sibling)
            };
        }
        digest
    }
}

struct TraceBuilder {
    values: Vec<KoalaBear>,
}

impl TraceBuilder {
    fn cell(&mut self, row: usize, column: usize) -> &mut KoalaBear {
        assert!(row < TRACE_ROWS);
        assert!(column < TRACE_COLUMNS);
        &mut self.values[row * TRACE_COLUMNS + column]
    }

    fn hash(&mut self, row: usize, left: &Digest, right: &Digest) -> Digest {
        let mut state = join(left, right);
        let start = row * TRACE_COLUMNS;
        let cells = &mut self.values[start..start + TRACE_COLUMNS];
        cells[..COLUMN_ROUNDS].copy_from_slice(&state);
        let mut column = COLUMN_ROUNDS;
        permute_recorded(&mut state, |value| {
            cells[column] = value;
            column += 1;
        });
        assert_eq!(column, COLUMN_REGISTER);
        core::array::from_fn(|index| state[index] + left[index])
    }

    fn input(&mut self, start: usize, spend: &Spend, asset: KoalaBear) -> (Digest, Digest) {
        let key_state = self.hash(start + NULLIFIER_KEY_OFFSET, &initial_value(TAG_NULLIFIER), &spend.key);
        let owner = self.hash(start + OWNER_OFFSET, &initial_value(TAG_OWNER), &spend.key);
        let owned = self.hash(start + COMMITMENT_OWNER_OFFSET, &initial_value(TAG_COMMITMENT), &owner);
        let valued = self.hash(start + VALUE_OFFSET, &owned, &value_block(spend.value, asset));
        let commitment = self.hash(start + COMMITMENT_BLINDING_OFFSET, &valued, &spend.blinding);
        let nullifier = self.hash(start + NULLIFIER_OFFSET, &key_state, &commitment);
        for row in start + OWNER_OFFSET..=start + NULLIFIER_OFFSET {
            for (index, element) in key_state.iter().enumerate() {
                *self.cell(row, COLUMN_REGISTER + index) = *element;
            }
        }
        let mut digest = commitment;
        for (level, sibling) in spend.siblings.iter().enumerate() {
            let row = start + TREE_OFFSET + level;
            let is_right = spend.is_right(level);
            *self.cell(row, COLUMN_DIRECTION) = KoalaBear::from_bool(is_right);
            digest = if is_right {
                self.hash(row, sibling, &digest)
            } else {
                self.hash(row, &digest, sibling)
            };
        }
        for row in start + VALUE_OFFSET..start + INPUT_ROWS {
            *self.cell(row, COLUMN_DUMMY) = KoalaBear::from_bool(spend.dummy);
        }
        (nullifier, digest)
    }

    fn output(&mut self, start: usize, note: &Note) -> Digest {
        let owned = self.hash(start, &initial_value(TAG_COMMITMENT), &note.owner);
        let valued = self.hash(
            start + OUTPUT_VALUE_OFFSET,
            &owned,
            &value_block(note.value, note.asset),
        );
        self.hash(start + OUTPUT_BLINDING_OFFSET, &valued, &note.blinding)
    }

    fn limbs(&mut self, note: usize, value: u64) {
        for (limb, element) in limbs(value).into_iter().enumerate() {
            let limb_value = element.as_canonical_u32();
            let last = LIMB_START[note] + LIMB_BITS - 1;
            for step in 0..LIMB_BITS {
                let prefix = limb_value >> (LIMB_BITS - 1 - step);
                *self.cell(LIMB_START[note] + step, COLUMN_BITS + limb) = KoalaBear::from_u32(prefix & 1);
                *self.cell(LIMB_START[note] + step, COLUMN_LIMBS + limb) = KoalaBear::from_u32(prefix);
            }
            for row in last..=VALUE_ROW[note] {
                *self.cell(row, COLUMN_LIMBS + limb) = element;
            }
        }
    }

    fn balance(&mut self, values: &[u64; NOTES], deposit: u64, withdrawal: u64) {
        let mut carry = 0i64;
        for limb in 0..VALUE_LIMBS {
            let part = |value: u64| i64::from(limbs(value)[limb].as_canonical_u32());
            let mut running = 0i64;
            for row in 0..TRACE_ROWS {
                *self.cell(row, COLUMN_BALANCE + limb) = KoalaBear::from_i64(running);
                if let Some(note) = VALUE_ROW.iter().position(|value_row| *value_row == row) {
                    running += if note < INPUT_NOTES {
                        part(values[note])
                    } else {
                        -part(values[note])
                    };
                }
            }
            carry = (running + part(deposit) - part(withdrawal) + carry) >> LIMB_BITS;
            if limb < CARRIES {
                let encoded = u32::try_from(carry + i64::from(CARRY_OFFSET)).expect("carry is bounded");
                assert!(encoded < 1 << CARRY_BITS);
                for bit in 0..CARRY_BITS {
                    let column = COLUMN_REGISTER + limb * CARRY_BITS + bit;
                    *self.cell(TRACE_ROWS - 1, column) = KoalaBear::from_u32((encoded >> bit) & 1);
                }
            }
        }
    }
}

fn check(witness: &SpendWitness, root: &Digest, deposit: u64, withdrawal: u64) -> Result<(), WitnessError> {
    let received: u128 = witness.inputs.iter().map(|input| u128::from(input.value)).sum();
    let sent: u128 = witness.outputs.iter().map(|output| u128::from(output.value)).sum();
    if received + u128::from(deposit) != sent + u128::from(withdrawal) {
        return Err(WitnessError::BalanceMismatch);
    }
    if witness.outputs.iter().any(|output| output.asset != witness.asset) {
        return Err(WitnessError::AssetMismatch);
    }
    if witness
        .inputs
        .iter()
        .any(|input| !input.dummy && input.root(witness.asset) != *root)
    {
        return Err(WitnessError::RootMismatch);
    }
    Ok(())
}

pub fn generate(
    witness: &SpendWitness,
    root: Digest,
    deposit: u64,
    withdrawal: u64,
    binding: [u16; BINDING_ELEMENTS],
) -> Result<(RowMajorMatrix<KoalaBear>, PublicStatement), WitnessError> {
    check(witness, &root, deposit, withdrawal)?;
    Ok(generate_unchecked(witness, root, deposit, withdrawal, binding))
}

pub fn generate_unchecked(
    witness: &SpendWitness,
    root: Digest,
    deposit: u64,
    withdrawal: u64,
    binding: [u16; BINDING_ELEMENTS],
) -> (RowMajorMatrix<KoalaBear>, PublicStatement) {
    let mut trace = TraceBuilder {
        values: vec![KoalaBear::ZERO; TRACE_ROWS * TRACE_COLUMNS],
    };
    let zero = [KoalaBear::ZERO; DIGEST_ELEMENTS];
    for row in 0..TRACE_ROWS {
        let _ = trace.hash(row, &zero, &zero);
        *trace.cell(row, COLUMN_ASSET) = witness.asset;
    }
    let nullifiers =
        core::array::from_fn(|note| trace.input(INPUT_START[note], &witness.inputs[note], witness.asset).0);
    let commitments = core::array::from_fn(|note| trace.output(OUTPUT_START[note], &witness.outputs[note]));
    let values: [u64; NOTES] = core::array::from_fn(|note| {
        if note < INPUT_NOTES {
            witness.inputs[note].value
        } else {
            witness.outputs[note - INPUT_NOTES].value
        }
    });
    for (note, value) in values.iter().enumerate() {
        trace.limbs(note, *value);
    }
    trace.balance(&values, deposit, withdrawal);
    let is_public = deposit != 0 || withdrawal != 0;
    let asset = if is_public { witness.asset } else { KoalaBear::ZERO };
    let statement = PublicStatement {
        root,
        nullifiers,
        commitments,
        deposit,
        withdrawal,
        asset,
        binding,
    };
    (RowMajorMatrix::new(trace.values, TRACE_COLUMNS), statement)
}
