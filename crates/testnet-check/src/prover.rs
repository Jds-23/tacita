use anyhow::Result;
use client::context::keccak;
use client::request::{Prover, SpendWitness, Statement};
use spec::note::encode_digest;

pub struct SpendProver;

impl Prover for SpendProver {
    type Error = anyhow::Error;

    fn prove(&self, statement: &Statement, _witness: &SpendWitness) -> Result<Vec<u8>> {
        let mut message = b"PQSWAP_STUB_VERIFIER_DO_NOT_RELEASE".to_vec();
        message.extend(encode_digest(&statement.root));
        message.extend(statement.nullifiers.iter().flat_map(encode_digest));
        message.extend(statement.commitments.iter().flat_map(encode_digest));
        let mut elements = vec![0u32; 4];
        elements.extend((0..4).map(|limb| (statement.withdrawal >> (16 * limb)) as u32 & 0xffff));
        elements.push(statement.asset);
        elements.extend(statement.binding_limbs().map(u32::from));
        message.extend(elements.iter().flat_map(|element| element.to_le_bytes()));
        let mut proof = keccak(&message).to_vec();
        proof.resize(84_000, 0xa5);
        Ok(proof)
    }
}
