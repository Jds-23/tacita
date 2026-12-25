use alloc::vec;
use alloc::vec::Vec;

use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_koala_bear::KoalaBear;
use p3_matrix::dense::RowMajorMatrix;
use spec::binding::HASH_BYTES;
use spec::hash::{
    DIGEST_ELEMENTS, Digest, TAG_AUTHORITY, TAG_COMMITMENT, TAG_NULLIFIER, TAG_OWNER, initial_value, join,
    permute_recorded,
};
use spec::note::{
    self, DIGEST_BYTES, EMPTY_LEAF, LIMB_BITS, PRIVATE_ASSET, TREE_DEPTH, VALUE_LIMBS, authority, encode_digest, inner,
    limbs, node, owner, value_block,
};

use crate::air::{CARRIES, CARRY_BITS, CARRY_OFFSET};
use crate::layout::*;
use crate::schedule::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WitnessError {
    ReservedAsset,
    AssetOutOfRange,
    BalanceMismatch,
    RootMismatch { input: usize },
    RepeatedNullifier,
}

#[derive(Clone)]
pub struct Secrets {
    pub spend_key: Digest,
    pub nullifier_key: Digest,
    pub blinding: Digest,
}

#[derive(Clone)]
pub struct Membership {
    pub leaf_index: u32,
    pub siblings: [Digest; TREE_DEPTH],
}

#[derive(Clone)]
pub enum Input {
    Note {
        secrets: Secrets,
        value: u64,
        membership: Membership,
    },
    Dummy {
        secrets: Secrets,
    },
}

#[derive(Clone)]
pub struct Output {
    pub owner: Digest,
    pub value: u64,
    pub blinding: Digest,
}

#[derive(Clone)]
pub struct Witness {
    pub inputs: [Input; INPUT_NOTES],
    pub outputs: [Output; OUTPUT_NOTES],
    pub root: Digest,
    pub withdrawal: u64,
    pub asset: u32,
    pub binding: [u8; HASH_BYTES],
}

const SECRETS_BYTES: usize = 3 * DIGEST_BYTES;
const INPUT_BYTES: usize = 1 + SECRETS_BYTES + 8 + 4 + TREE_DEPTH * DIGEST_BYTES;
const OUTPUT_BYTES: usize = 2 * DIGEST_BYTES + 8;
pub const WITNESS_BYTES: usize =
    INPUT_NOTES * INPUT_BYTES + OUTPUT_NOTES * OUTPUT_BYTES + DIGEST_BYTES + 8 + 4 + HASH_BYTES;

const UNUSED_MEMBERSHIP: Membership = Membership {
    leaf_index: 0,
    siblings: [EMPTY_LEAF; TREE_DEPTH],
};

const _: () = assert!(TREE_DEPTH == u32::BITS as usize);

impl Membership {
    fn is_right(&self, level: usize) -> bool {
        (self.leaf_index >> level) & 1 == 1
    }

    pub fn root(&self, commitment: &Digest) -> Digest {
        let mut digest = *commitment;
        for (level, sibling) in self.siblings.iter().enumerate() {
            digest = if self.is_right(level) {
                node(sibling, &digest)
            } else {
                node(&digest, sibling)
            };
        }
        digest
    }
}

impl Input {
    pub fn secrets(&self) -> &Secrets {
        match self {
            Self::Note { secrets, .. } | Self::Dummy { secrets } => secrets,
        }
    }

    pub fn value(&self) -> u64 {
        match self {
            Self::Note { value, .. } => *value,
            Self::Dummy { .. } => 0,
        }
    }

    pub fn is_dummy(&self) -> bool {
        matches!(self, Self::Dummy { .. })
    }

    fn membership(&self) -> &Membership {
        match self {
            Self::Note { membership, .. } => membership,
            Self::Dummy { .. } => &UNUSED_MEMBERSHIP,
        }
    }

    pub fn commitment(&self, asset: u32) -> Digest {
        let secrets = self.secrets();
        let owner = owner(&authority(&secrets.spend_key), &secrets.nullifier_key);
        note::commitment(
            &inner(&owner, &secrets.blinding),
            self.value(),
            KoalaBear::from_u32(asset),
        )
    }

    pub fn nullifier(&self, asset: u32) -> Digest {
        note::nullifier(&self.secrets().nullifier_key, &self.commitment(asset))
    }
}

impl Witness {
    pub fn write_bytes(&self, output: &mut Vec<u8>) {
        let start = output.len();
        for input in &self.inputs {
            let secrets = input.secrets();
            output.push(u8::from(input.is_dummy()));
            for digest in [&secrets.spend_key, &secrets.nullifier_key, &secrets.blinding] {
                output.extend_from_slice(&encode_digest(digest));
            }
            output.extend_from_slice(&input.value().to_be_bytes());
            let membership = input.membership();
            output.extend_from_slice(&membership.leaf_index.to_be_bytes());
            for sibling in &membership.siblings {
                output.extend_from_slice(&encode_digest(sibling));
            }
        }
        for note in &self.outputs {
            output.extend_from_slice(&encode_digest(&note.owner));
            output.extend_from_slice(&note.value.to_be_bytes());
            output.extend_from_slice(&encode_digest(&note.blinding));
        }
        output.extend_from_slice(&encode_digest(&self.root));
        output.extend_from_slice(&self.withdrawal.to_be_bytes());
        output.extend_from_slice(&self.asset.to_be_bytes());
        output.extend_from_slice(&self.binding);
        assert_eq!(output.len() - start, WITNESS_BYTES);
    }
}

struct TraceBuilder {
    values: Vec<KoalaBear>,
}

pub fn fill_hash(cells: &mut [KoalaBear], left: &Digest, right: &Digest) -> Digest {
    assert_eq!(cells.len(), TRACE_COLUMNS);
    let mut state = join(left, right);
    cells[..COLUMN_ROUNDS].copy_from_slice(&state);
    let mut column = COLUMN_ROUNDS;
    permute_recorded(&mut state, |value| {
        cells[column] = value;
        column += 1;
    });
    assert_eq!(column, COLUMN_REGISTER);
    core::array::from_fn(|index| state[index] + left[index])
}

impl TraceBuilder {
    fn cell(&mut self, row: usize, column: usize) -> &mut KoalaBear {
        assert!(row < TRACE_ROWS);
        assert!(column < TRACE_COLUMNS);
        &mut self.values[row * TRACE_COLUMNS + column]
    }

    fn hash(&mut self, row: usize, left: &Digest, right: &Digest) -> Digest {
        let start = row * TRACE_COLUMNS;
        fill_hash(&mut self.values[start..start + TRACE_COLUMNS], left, right)
    }

    fn register(&mut self, row: usize, digest: &Digest) {
        for (index, element) in digest.iter().enumerate() {
            *self.cell(row, COLUMN_REGISTER + index) = *element;
        }
    }

    fn input(&mut self, start: usize, input: &Input, asset: KoalaBear) -> Digest {
        let secrets = input.secrets();
        let authority = self.hash(
            start + AUTHORITY_OFFSET,
            &initial_value(TAG_AUTHORITY),
            &secrets.spend_key,
        );
        let bound = self.hash(start + BOUND_OFFSET, &initial_value(TAG_OWNER), &authority);
        let owner = self.hash(start + OWNER_OFFSET, &bound, &secrets.nullifier_key);
        let keyed = self.hash(
            start + NULLIFIER_KEY_OFFSET,
            &initial_value(TAG_NULLIFIER),
            &secrets.nullifier_key,
        );
        let owned = self.hash(start + OWNED_OFFSET, &initial_value(TAG_COMMITMENT), &owner);
        let inner = self.hash(start + INNER_OFFSET, &owned, &secrets.blinding);
        let commitment = self.hash(start + VALUE_OFFSET, &inner, &value_block(input.value(), asset));
        let nullifier = self.hash(start + NULLIFIER_OFFSET, &keyed, &commitment);
        self.register(start + NULLIFIER_KEY_OFFSET, &owner);
        for row in start + OWNED_OFFSET..=start + NULLIFIER_OFFSET {
            self.register(row, &keyed);
        }
        self.path(start + TREE_OFFSET, input.membership(), &commitment);
        for row in start + VALUE_OFFSET..start + INPUT_ROWS {
            *self.cell(row, COLUMN_DUMMY) = KoalaBear::from_bool(input.is_dummy());
        }
        nullifier
    }

    fn path(&mut self, start: usize, membership: &Membership, commitment: &Digest) {
        let mut digest = *commitment;
        for (level, sibling) in membership.siblings.iter().enumerate() {
            let is_right = membership.is_right(level);
            *self.cell(start + level, COLUMN_DIRECTION) = KoalaBear::from_bool(is_right);
            digest = if is_right {
                self.hash(start + level, sibling, &digest)
            } else {
                self.hash(start + level, &digest, sibling)
            };
        }
    }

    fn output(&mut self, start: usize, output: &Output, asset: KoalaBear) -> Digest {
        let owned = self.hash(
            start + OUTPUT_OWNED_OFFSET,
            &initial_value(TAG_COMMITMENT),
            &output.owner,
        );
        let inner = self.hash(start + OUTPUT_INNER_OFFSET, &owned, &output.blinding);
        self.hash(start + OUTPUT_VALUE_OFFSET, &inner, &value_block(output.value, asset))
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

fn check(witness: &Witness, deposit: u64) -> Result<(), WitnessError> {
    if witness.asset == PRIVATE_ASSET {
        return Err(WitnessError::ReservedAsset);
    }
    if witness.asset >= KoalaBear::ORDER_U32 {
        return Err(WitnessError::AssetOutOfRange);
    }
    let received: u128 = witness.inputs.iter().map(|input| u128::from(input.value())).sum();
    let sent: u128 = witness.outputs.iter().map(|output| u128::from(output.value)).sum();
    if received + u128::from(deposit) != sent + u128::from(witness.withdrawal) {
        return Err(WitnessError::BalanceMismatch);
    }
    for (index, input) in witness.inputs.iter().enumerate() {
        if let Input::Note { membership, .. } = input
            && membership.root(&input.commitment(witness.asset)) != witness.root
        {
            return Err(WitnessError::RootMismatch { input: index });
        }
    }
    Ok(())
}

pub fn generate(witness: &Witness, deposit: u64) -> Result<(RowMajorMatrix<KoalaBear>, PublicStatement), WitnessError> {
    check(witness, deposit)?;
    let (trace, statement) = generate_unchecked(witness, deposit);
    if statement.nullifiers[0] == statement.nullifiers[1] {
        return Err(WitnessError::RepeatedNullifier);
    }
    Ok((trace, statement))
}

pub fn generate_unchecked(witness: &Witness, deposit: u64) -> (RowMajorMatrix<KoalaBear>, PublicStatement) {
    let mut trace = TraceBuilder {
        values: vec![KoalaBear::ZERO; TRACE_ROWS * TRACE_COLUMNS],
    };
    let hidden_asset = KoalaBear::from_u32(witness.asset);
    let zero = [KoalaBear::ZERO; DIGEST_ELEMENTS];
    for row in 0..TRACE_ROWS {
        let _ = trace.hash(row, &zero, &zero);
        *trace.cell(row, COLUMN_ASSET) = hidden_asset;
    }
    let nullifiers = core::array::from_fn(|note| trace.input(INPUT_START[note], &witness.inputs[note], hidden_asset));
    let commitments =
        core::array::from_fn(|note| trace.output(OUTPUT_START[note], &witness.outputs[note], hidden_asset));
    let values: [u64; NOTES] = core::array::from_fn(|note| {
        if note < INPUT_NOTES {
            witness.inputs[note].value()
        } else {
            witness.outputs[note - INPUT_NOTES].value
        }
    });
    for (note, value) in values.iter().enumerate() {
        trace.limbs(note, *value);
    }
    trace.balance(&values, deposit, witness.withdrawal);
    let is_public = deposit != 0 || witness.withdrawal != 0;
    let statement = PublicStatement {
        root: witness.root,
        nullifiers,
        commitments,
        deposit,
        withdrawal: witness.withdrawal,
        asset: if is_public {
            hidden_asset
        } else {
            KoalaBear::from_u32(PRIVATE_ASSET)
        },
        binding: binding_limbs(&witness.binding),
    };
    (RowMajorMatrix::new(trace.values, TRACE_COLUMNS), statement)
}
