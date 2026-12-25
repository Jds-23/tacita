#![no_std]

use soroban_sdk::{Bytes, Env, contract, contracterror, contractimpl, contractmeta};

pub const STUB_MARKER: &str = "PQSWAP_STUB_VERIFIER_DO_NOT_RELEASE";
pub const PROOF_PREFIX_BYTES: u32 = 32;

contractmeta!(key = "stub", val = "PQSWAP_STUB_VERIFIER_DO_NOT_RELEASE");

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum StubError {
    ProofRejected = 8,
}

#[contract]
pub struct StubVerifier;

#[contractimpl]
impl StubVerifier {
    pub fn verify(env: Env, public_values: Bytes, proof: Bytes) -> Result<(), StubError> {
        let mut message = Bytes::from_slice(&env, STUB_MARKER.as_bytes());
        message.append(&public_values);
        let expected: Bytes = env.crypto().keccak256(&message).to_bytes().into();
        if proof.len() < PROOF_PREFIX_BYTES || proof.slice(..PROOF_PREFIX_BYTES) != expected {
            return Err(StubError::ProofRejected);
        }
        Ok(())
    }
}
