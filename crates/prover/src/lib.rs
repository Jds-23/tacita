mod randomness;

use proof_system::prover::prove_spend;
use proof_system::spend::verify_spend;
use proof_system::wire::Reader;
use statement::layout::PUBLIC_VALUES;

pub use proof_system::prover::ProveError;
pub use proof_system::spend::SpendError;
pub use proof_system::verifier::VerifyError;
pub use proof_system::wire::WireError;
pub use randomness::{RandomnessUnavailable, random_secrets};
pub use spec::hash::Digest;
pub use statement::layout::{PUBLIC_BYTES, PublicStatement};
pub use statement::witness::{Input, Membership, Output, Secrets, Witness, WitnessError};

pub struct SpendProof {
    pub bytes: Vec<u8>,
    pub statement: PublicStatement,
}

pub fn prove(witness: &Witness) -> Result<SpendProof, ProveError> {
    let (bytes, statement) = prove_spend(witness)?;
    Ok(SpendProof { bytes, statement })
}

pub fn verify(statement: &PublicStatement, proof: &[u8]) -> Result<(), SpendError> {
    verify_spend(&statement.to_elements(), proof)
}

pub fn verify_encoded(public_values: &[u8], proof: &[u8]) -> Result<(), SpendError> {
    let mut reader = Reader::new(public_values);
    let public = reader.elements(PUBLIC_VALUES).map_err(SpendError::Encoding)?;
    reader.finish().map_err(SpendError::Encoding)?;
    verify_spend(&public, proof)
}
