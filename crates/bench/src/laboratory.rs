use std::time::{Duration, Instant};

use p3_uni_stark::prove;
use proof_system::config::*;
use proof_system::keccak::Keccak;
use proof_system::wire::{decode, encode};
use rand::rngs::{StdRng, SysRng};
use rand::{SeedableRng, TryRng};
use statement::air::SpendAir;

use crate::harness::Case;

pub const SEED_BYTES: usize = 32;

pub type Seed = [u8; SEED_BYTES];

fn seeded_config(salt: Seed, mask: Seed) -> Config<StdRng> {
    let val_mmcs = ValMmcs::new(
        LeafHash::new(Keccak {}),
        NodeHash::new(Keccak {}),
        CAP_HEIGHT,
        StdRng::from_seed(salt),
    );
    let fri = SPEND_PARAMETERS.fri(ChallengeMmcs::new(val_mmcs.clone()));
    let pcs = HidingPcs::new(Dft::default(), val_mmcs, fri, RANDOM_CODEWORDS, StdRng::from_seed(mask));
    let challenger = Challenger::from_hasher(TRANSCRIPT_DOMAIN.to_vec(), Keccak {});
    Config::new(pcs, challenger).with_ood_proof_of_work_bits(SPEND_PARAMETERS.point_grinding_bits)
}

fn random_seed() -> Seed {
    let mut seed = [0u8; SEED_BYTES];
    SysRng
        .try_fill_bytes(&mut seed)
        .expect("operating system randomness is available");
    seed
}

pub struct LaboratoryProof {
    pub bytes: Vec<u8>,
    pub decoded: DecodedProof,
    pub elapsed: Duration,
}

pub fn prove_seeded(case: &Case, salt: Seed, mask: Seed) -> LaboratoryProof {
    let config = seeded_config(salt, mask);
    let started = Instant::now();
    let proof = prove(&config, &SpendAir::new(), case.trace.clone(), &case.public).expect("hiding budget holds");
    let elapsed = started.elapsed();
    let bytes = encode(&proof);
    let decoded = decode(&bytes, &proof_system::spend::SPEND_SHAPE).expect("proof decodes");
    assert_eq!(encode(&decoded), bytes);
    LaboratoryProof {
        bytes,
        decoded,
        elapsed,
    }
}

pub fn prove_unchecked(case: &Case) -> LaboratoryProof {
    prove_seeded(case, random_seed(), random_seed())
}
