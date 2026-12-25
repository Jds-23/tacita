use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::KoalaBear;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use spec::hash::Digest;
use spec::note::{EMPTY_LEAF, TREE_DEPTH, WIDE_DIGEST_BYTES, authority, owner, reduce_digest};
use statement::schedule::{INPUT_NOTES, OUTPUT_NOTES};
use statement::witness::{Input, Membership, Output, Secrets, Witness};

const FIXTURE_SEED: u64 = 7;
const FIXTURE_ASSET: u32 = 5;
const FIXTURE_LEAVES: [u32; INPUT_NOTES] = [0x9234_5678, 0x9234_5679];
const FIXTURE_INPUT_VALUES: [u64; INPUT_NOTES] = [u64::MAX - 70_000, 65_535];
const FIXTURE_WITHDRAWAL: u64 = 1_234_567_890_123;
const FIXTURE_FIRST_OUTPUT: u64 = 0x1_0000_ffff;
const FIXTURE_TRANSFER_OUTPUT: u64 = 0x8000_ffff_0001_ffff;

#[derive(Clone)]
pub struct Fixture {
    pub witness: Witness,
    pub deposit: u64,
}

fn random_digest(randomness: &mut StdRng) -> Digest {
    let mut bytes = [0u8; WIDE_DIGEST_BYTES];
    bytes.fill_with(|| randomness.random::<u8>());
    reduce_digest(&bytes)
}

fn random_secrets(randomness: &mut StdRng) -> Secrets {
    Secrets {
        spend_key: random_digest(randomness),
        nullifier_key: random_digest(randomness),
        blinding: random_digest(randomness),
    }
}

fn output(randomness: &mut StdRng, value: u64) -> Output {
    let secrets = random_secrets(randomness);
    Output {
        owner: owner(&authority(&secrets.spend_key), &secrets.nullifier_key),
        value,
        blinding: secrets.blinding,
    }
}

pub fn spend() -> Fixture {
    let mut randomness = StdRng::seed_from_u64(FIXTURE_SEED);
    let note = |secrets: Secrets, value: u64, membership: Membership| Input::Note {
        secrets,
        value,
        membership,
    };
    let secrets: [Secrets; INPUT_NOTES] = core::array::from_fn(|_| random_secrets(&mut randomness));
    let mut siblings: [Digest; TREE_DEPTH] = core::array::from_fn(|_| random_digest(&mut randomness));
    let unplaced = Membership {
        leaf_index: 0,
        siblings: [EMPTY_LEAF; TREE_DEPTH],
    };
    let commitments: [Digest; INPUT_NOTES] = core::array::from_fn(|index| {
        note(secrets[index].clone(), FIXTURE_INPUT_VALUES[index], unplaced.clone()).commitment(FIXTURE_ASSET)
    });
    assert_eq!(FIXTURE_LEAVES[0] ^ 1, FIXTURE_LEAVES[1]);
    siblings[0] = commitments[1];
    let root = Membership {
        leaf_index: FIXTURE_LEAVES[0],
        siblings,
    }
    .root(&commitments[0]);
    let inputs = core::array::from_fn(|index| {
        let mut path = siblings;
        path[0] = commitments[1 - index];
        note(
            secrets[index].clone(),
            FIXTURE_INPUT_VALUES[index],
            Membership {
                leaf_index: FIXTURE_LEAVES[index],
                siblings: path,
            },
        )
    });
    let total: u128 = FIXTURE_INPUT_VALUES.iter().map(|value| u128::from(*value)).sum();
    let change = total - u128::from(FIXTURE_WITHDRAWAL) - u128::from(FIXTURE_FIRST_OUTPUT);
    let values: [u64; OUTPUT_NOTES] = [
        FIXTURE_FIRST_OUTPUT,
        u64::try_from(change).expect("fixture change fits a 64-bit note"),
    ];
    let outputs = core::array::from_fn(|index| output(&mut randomness, values[index]));
    Fixture {
        witness: Witness {
            inputs,
            outputs,
            root,
            withdrawal: FIXTURE_WITHDRAWAL,
            asset: FIXTURE_ASSET,
            binding: randomness.random(),
        },
        deposit: 0,
    }
}

fn empty(input: &Input) -> Input {
    Input::Dummy {
        secrets: input.secrets().clone(),
    }
}

pub fn transfer() -> Fixture {
    let mut fixture = spend();
    let witness = &mut fixture.witness;
    witness.inputs[1] = empty(&witness.inputs[1]);
    witness.outputs[0].value = FIXTURE_TRANSFER_OUTPUT;
    witness.outputs[1].value = witness.inputs[0].value() - FIXTURE_TRANSFER_OUTPUT;
    witness.withdrawal = 0;
    fixture
}

pub fn deposit() -> Fixture {
    let mut fixture = spend();
    let witness = &mut fixture.witness;
    witness.inputs = core::array::from_fn(|index| empty(&witness.inputs[index]));
    witness.outputs[0].value = u64::MAX;
    witness.outputs[1].value = 0;
    witness.withdrawal = 0;
    fixture.deposit = u64::MAX;
    fixture
}

pub fn inflated() -> Fixture {
    let mut fixture = spend();
    fixture.witness.outputs[0].value += 1;
    fixture
}

pub fn wrapped() -> Fixture {
    let mut fixture = deposit();
    fixture.witness.outputs[1].value = 1;
    fixture.deposit = 0;
    fixture
}

pub fn outsider() -> Fixture {
    let mut fixture = spend();
    fixture.witness.root[0] += KoalaBear::ONE;
    fixture
}
