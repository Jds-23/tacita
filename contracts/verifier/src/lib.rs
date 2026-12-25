#![no_std]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;

use proof_system::config::{Parameters, SPEND_PARAMETERS, build};
use proof_system::randomness::NoRandomness;
use proof_system::verifier::verify;
use proof_system::wire::{ELEMENT_BYTES, Reader, Shape, WireError, decode};
use soroban_sdk::{Bytes, Env, contract, contracterror, contractimpl};
use statement::schedule::LOG_TRACE_ROWS;
#[cfg(feature = "tunable")]
use {
    p3_field::RawDataSerializable,
    statement::hash::{TAG_COMMITMENT, compress, initial_value},
};

#[cfg(feature = "baseline")]
use statement::baseline::{BASELINE_COLUMNS as TRACE_COLUMNS, BASELINE_PUBLIC_VALUES as PUBLIC_VALUES, FibonacciAir};
#[cfg(not(feature = "baseline"))]
use statement::{
    air::SpendAir,
    layout::{PUBLIC_VALUES, TRACE_COLUMNS},
};

#[cfg(not(feature = "baseline"))]
pub const QUOTIENT_CHUNKS: usize = 8;
#[cfg(feature = "baseline")]
pub const QUOTIENT_CHUNKS: usize = 4;
#[cfg(feature = "tunable")]
pub const COMPRESSIONS_LIMIT: u32 = 1024;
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

fn shape(parameters: Parameters) -> Shape {
    Shape {
        parameters,
        trace_columns: TRACE_COLUMNS,
        quotient_chunks: QUOTIENT_CHUNKS,
        log_trace_rows: LOG_TRACE_ROWS,
    }
}

fn copy(bytes: &Bytes) -> Vec<u8> {
    let mut buffer = vec![0u8; bytes.len() as usize];
    bytes.copy_into_slice(&mut buffer);
    buffer
}

fn check(parameters: Parameters, public_values: &Bytes, proof: &Bytes) -> Result<(), VerifierError> {
    if public_values.len() as usize != PUBLIC_VALUES * ELEMENT_BYTES {
        return Err(VerifierError::PublicValuesLength);
    }
    if proof.len() as usize > PROOF_BYTES_LIMIT {
        return Err(VerifierError::ProofLength);
    }
    let shape = shape(parameters);
    let public_bytes = copy(public_values);
    let mut reader = Reader::new(&public_bytes);
    let public = reader.elements(PUBLIC_VALUES)?;
    reader.finish()?;
    let decoded = decode(&copy(proof), &shape)?;
    let config = build(&parameters, [NoRandomness, NoRandomness]);
    #[cfg(not(feature = "baseline"))]
    let air = SpendAir::new();
    #[cfg(feature = "baseline")]
    let air = FibonacciAir;
    verify(&config, &air, &shape, &decoded, &public).map_err(|_| VerifierError::ProofRejected)
}

#[contract]
pub struct Verifier;

#[cfg(not(feature = "tunable"))]
#[contractimpl]
impl Verifier {
    pub fn verify(_environment: Env, public_values: Bytes, proof: Bytes) -> Result<(), VerifierError> {
        check(SPEND_PARAMETERS, &public_values, &proof)
    }
}

#[cfg(feature = "tunable")]
#[contractimpl]
impl Verifier {
    pub fn verify_with(
        _environment: Env,
        log_blowup: u32,
        queries: u32,
        public_values: Bytes,
        proof: Bytes,
    ) -> Result<(), VerifierError> {
        let parameters = Parameters {
            log_blowup: log_blowup as usize,
            queries: queries as usize,
            ..SPEND_PARAMETERS
        };
        check(parameters, &public_values, &proof)
    }

    pub fn hash_chain(_environment: Env, compressions: u32) -> u32 {
        let sibling = initial_value(TAG_COMMITMENT);
        let mut digest = sibling;
        for _ in 0..compressions.min(COMPRESSIONS_LIMIT) {
            digest = compress(&digest, &sibling);
        }
        u32::from_le_bytes(digest[0].into_bytes())
    }
}
