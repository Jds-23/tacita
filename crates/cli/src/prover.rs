use std::fmt;

use client::request::{Prover, SpendWitness, Statement};

pub struct SpendProver;

#[derive(Debug)]
pub struct ProverMissing;

impl fmt::Display for ProverMissing {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("this build has no prover yet")
    }
}

impl std::error::Error for ProverMissing {}

impl Prover for SpendProver {
    type Error = ProverMissing;

    fn prove(&self, _statement: &Statement, _witness: &SpendWitness) -> Result<Vec<u8>, ProverMissing> {
        Err(ProverMissing)
    }
}
