#![no_std]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;

use proof_system::spend::{SpendError, verify_spend};
use proof_system::wire::{Reader, WireError};
use soroban_sdk::{Bytes, Env, contract, contracterror, contractimpl};
use statement::layout::{PUBLIC_BYTES, PUBLIC_VALUES};

pub const PROOF_BYTES_LIMIT: usize = 131_072;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum VerifierError {
    PublicValuesLength = 1,
    ProofLength = 2,
    Truncated = 3,
    TrailingBytes = 4,
    NonCanonicalElement = 5,
    TooManySiblings = 6,
    ShapeMismatch = 7,
    ProofRejected = 8,
    LimbOutOfRange = 9,
}

impl From<WireError> for VerifierError {
    fn from(error: WireError) -> Self {
        match error {
            WireError::Truncated => Self::Truncated,
            WireError::TrailingBytes => Self::TrailingBytes,
            WireError::NonCanonicalElement => Self::NonCanonicalElement,
            WireError::TooManySiblings => Self::TooManySiblings,
            WireError::ShapeMismatch => Self::ShapeMismatch,
        }
    }
}

impl From<SpendError> for VerifierError {
    fn from(error: SpendError) -> Self {
        match error {
            SpendError::Encoding(error) => error.into(),
            SpendError::LimbOutOfRange => Self::LimbOutOfRange,
            SpendError::Rejected(_) => Self::ProofRejected,
        }
    }
}

fn copy(bytes: &Bytes) -> Vec<u8> {
    let mut buffer = vec![0u8; bytes.len() as usize];
    bytes.copy_into_slice(&mut buffer);
    buffer
}

#[contract]
pub struct Verifier;

#[contractimpl]
impl Verifier {
    pub fn verify(_environment: Env, public_values: Bytes, proof: Bytes) -> Result<(), VerifierError> {
        if public_values.len() as usize != PUBLIC_BYTES {
            return Err(VerifierError::PublicValuesLength);
        }
        if proof.len() as usize > PROOF_BYTES_LIMIT {
            return Err(VerifierError::ProofLength);
        }
        let public_bytes = copy(&public_values);
        let mut reader = Reader::new(&public_bytes);
        let public = reader.elements(PUBLIC_VALUES)?;
        reader.finish()?;
        verify_spend(&public, &copy(&proof))?;
        Ok(())
    }
}
