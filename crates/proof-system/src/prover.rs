use alloc::vec::Vec;
use core::fmt;

use hkdf::Hkdf;
use p3_uni_stark::prove;
use rand::SeedableRng;
use rand::rngs::StdRng;
use sha2::Sha256;
use statement::air::SpendAir;
use statement::layout::{PUBLIC_BYTES, PublicStatement};
use statement::witness::{WITNESS_BYTES, Witness, WitnessError, generate};
use zeroize::Zeroizing;

use crate::config::build;
use crate::spend::{SpendError, verify_spend};
use crate::wire::encode;

const ENTROPY_BYTES: usize = 32;
const SEED_BYTES: usize = 32;
const POOL_DEPOSIT: u64 = 0;
const SALT_LABEL: &[u8] = b"pqswap/prover/v1/salt";
const MASK_LABEL: &[u8] = b"pqswap/prover/v1/mask";

type Seed = Zeroizing<[u8; SEED_BYTES]>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProveError {
    Witness(WitnessError),
    RandomnessUnavailable,
    ProverFailed,
    ProofUnverifiable(SpendError),
}

impl fmt::Display for ProveError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Witness(error) => write!(formatter, "invalid witness: {error:?}"),
            Self::RandomnessUnavailable => formatter.write_str("operating system randomness is unavailable"),
            Self::ProverFailed => formatter.write_str("the prover could not produce a proof"),
            Self::ProofUnverifiable(error) => write!(formatter, "the new proof does not verify: {error}"),
        }
    }
}

impl core::error::Error for ProveError {}

struct Seeds {
    salt: Seed,
    mask: Seed,
}

fn fresh_seeds(witness: &Witness, statement: &PublicStatement) -> Result<Seeds, ProveError> {
    let mut entropy = Zeroizing::new([0u8; ENTROPY_BYTES]);
    getrandom::fill(entropy.as_mut_slice()).map_err(|_| ProveError::RandomnessUnavailable)?;
    let mut material = Zeroizing::new(Vec::with_capacity(ENTROPY_BYTES + WITNESS_BYTES + PUBLIC_BYTES));
    material.extend_from_slice(entropy.as_slice());
    witness.write_bytes(&mut material);
    material.extend_from_slice(&statement.to_bytes());
    let derivation = Hkdf::<Sha256>::new(None, &material);
    let seed = |label: &[u8]| {
        let mut seed: Seed = Zeroizing::new([0u8; SEED_BYTES]);
        derivation
            .expand(label, seed.as_mut_slice())
            .expect("a seed is shorter than the HKDF output limit");
        seed
    };
    let seeds = Seeds {
        salt: seed(SALT_LABEL),
        mask: seed(MASK_LABEL),
    };
    assert!(*seeds.salt != [0; SEED_BYTES] && *seeds.mask != [0; SEED_BYTES]);
    assert!(*seeds.salt != *seeds.mask);
    Ok(seeds)
}

pub fn prove_spend(witness: &Witness) -> Result<(Vec<u8>, PublicStatement), ProveError> {
    let (trace, statement) = generate(witness, POOL_DEPOSIT).map_err(ProveError::Witness)?;
    let seeds = fresh_seeds(witness, &statement)?;
    let config = build(StdRng::from_seed(*seeds.salt), StdRng::from_seed(*seeds.mask));
    let public = statement.to_elements();
    let proof = prove(&config, &SpendAir::new(), trace, &public).map_err(|_| ProveError::ProverFailed)?;
    let bytes = encode(&proof);
    verify_spend(&public, &bytes).map_err(ProveError::ProofUnverifiable)?;
    Ok((bytes, statement))
}
