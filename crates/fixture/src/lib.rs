use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::KoalaBear;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use statement::hash::{DIGEST_ELEMENTS, Digest, compress};
use statement::layout::BINDING_ELEMENTS;
use statement::schedule::{INPUT_NOTES, OUTPUT_NOTES, TREE_DEPTH};
use statement::witness::{Note, Spend, SpendWitness, owner};

const FIXTURE_SEED: u64 = 7;
const FIXTURE_ASSET: u32 = 5;
const FIXTURE_LEAVES: [u32; INPUT_NOTES] = [0x9234_5678, 0x9234_5679];
const FIXTURE_INPUT_VALUES: [u64; INPUT_NOTES] = [u64::MAX - 70_000, 65_535];
const FIXTURE_WITHDRAWAL: u64 = 1_234_567_890_123;
const FIXTURE_FIRST_OUTPUT: u64 = 0x1_0000_ffff;

pub struct Fixture {
    pub witness: SpendWitness,
    pub root: Digest,
    pub deposit: u64,
    pub withdrawal: u64,
    pub binding: [u16; BINDING_ELEMENTS],
}

fn random_digest(randomness: &mut StdRng) -> Digest {
    core::array::from_fn(|_| randomness.random::<KoalaBear>())
}

pub fn spend() -> Fixture {
    let mut randomness = StdRng::seed_from_u64(FIXTURE_SEED);
    let asset = KoalaBear::from_u32(FIXTURE_ASSET);
    let mut inputs: [Spend; INPUT_NOTES] = core::array::from_fn(|note| Spend {
        key: random_digest(&mut randomness),
        value: FIXTURE_INPUT_VALUES[note],
        blinding: random_digest(&mut randomness),
        leaf_index: FIXTURE_LEAVES[note],
        siblings: [[KoalaBear::ZERO; DIGEST_ELEMENTS]; TREE_DEPTH],
        dummy: false,
    });
    assert_eq!(FIXTURE_LEAVES[0] ^ 1, FIXTURE_LEAVES[1]);
    let commitments = [inputs[0].note(asset).commitment(), inputs[1].note(asset).commitment()];
    inputs[0].siblings[0] = commitments[1];
    inputs[1].siblings[0] = commitments[0];
    assert_ne!(
        compress(&commitments[0], &commitments[1]),
        compress(&commitments[1], &commitments[0])
    );
    for level in 1..TREE_DEPTH {
        let sibling = random_digest(&mut randomness);
        inputs[0].siblings[level] = sibling;
        inputs[1].siblings[level] = sibling;
    }
    let total: u128 = FIXTURE_INPUT_VALUES.iter().map(|value| u128::from(*value)).sum();
    let change = total - u128::from(FIXTURE_WITHDRAWAL) - u128::from(FIXTURE_FIRST_OUTPUT);
    let values: [u64; OUTPUT_NOTES] = [
        FIXTURE_FIRST_OUTPUT,
        u64::try_from(change).expect("fixture change fits a 64-bit note"),
    ];
    let outputs = core::array::from_fn(|note| Note {
        owner: owner(&random_digest(&mut randomness)),
        value: values[note],
        asset,
        blinding: random_digest(&mut randomness),
    });
    let root = inputs[0].root(asset);
    assert_eq!(root, inputs[1].root(asset));
    let binding = core::array::from_fn(|_| randomness.random::<u16>());
    Fixture {
        witness: SpendWitness { asset, inputs, outputs },
        root,
        deposit: 0,
        withdrawal: FIXTURE_WITHDRAWAL,
        binding,
    }
}

pub fn deposit() -> Fixture {
    let mut fixture = spend();
    for input in &mut fixture.witness.inputs {
        input.dummy = true;
        input.value = 0;
    }
    fixture.witness.outputs[0].value = u64::MAX;
    fixture.witness.outputs[1].value = 0;
    fixture.deposit = u64::MAX;
    fixture.withdrawal = 0;
    fixture
}

pub fn transfer() -> Fixture {
    let mut fixture = spend();
    fixture.witness.inputs[1].value = 0;
    fixture.witness.inputs[1].dummy = true;
    fixture.witness.outputs[0].value = 0x8000_ffff_0001_ffff;
    fixture.witness.outputs[1].value = fixture.witness.inputs[0].value - fixture.witness.outputs[0].value;
    fixture.withdrawal = 0;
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
    fixture.root[0] += KoalaBear::ONE;
    fixture
}

pub fn valued_dummy() -> Fixture {
    let mut fixture = outsider();
    for input in &mut fixture.witness.inputs {
        input.dummy = true;
    }
    fixture
}

pub fn foreign_asset() -> Fixture {
    let mut fixture = spend();
    fixture.witness.outputs[0].asset += KoalaBear::ONE;
    fixture
}
