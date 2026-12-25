#![forbid(unsafe_code)]

use core::fmt;

use api::encoding::Hex32;
use api::pool::SpendCall;
use client::context::{PoolContext, keccak};
use client::request::{InputWitness, OutputWitness, Prover, RequestError, SpendWitness, Statement, binding, limbs};
use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_koala_bear::KoalaBear;
use prover::{Input, Membership, Output, ProveError, PublicStatement, Secrets, Witness};
use spec::binding::Hash;
use spec::note::decode_digest;

pub struct SpendProver;

#[derive(Debug)]
pub enum ProofFailure {
    Prover(ProveError),
    StatementMismatch,
}

impl fmt::Display for ProofFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Prover(error) => error.fmt(formatter),
            Self::StatementMismatch => formatter.write_str("the prover proved a different statement"),
        }
    }
}

impl std::error::Error for ProofFailure {}

fn input(witness: &SpendWitness, input: &InputWitness) -> Input {
    let secrets = Secrets {
        spend_key: witness.spend_key.expose(),
        nullifier_key: witness.nullifier_key.expose(),
        blinding: input.blinding.expose(),
    };
    if input.dummy {
        assert!(input.value == 0);
        return Input::Dummy { secrets };
    }
    Input::Note {
        secrets,
        value: input.value,
        membership: Membership {
            leaf_index: input.leaf_index,
            siblings: input.path,
        },
    }
}

fn output(output: &OutputWitness) -> Output {
    Output {
        owner: output.owner,
        value: output.value,
        blinding: output.blinding.expose(),
    }
}

fn is_same(expected: &Statement, proved: &PublicStatement) -> bool {
    proved.root == expected.root
        && proved.nullifiers == expected.nullifiers
        && proved.commitments == expected.commitments
        && proved.deposit == 0
        && proved.withdrawal == expected.withdrawal
        && proved.asset.as_canonical_u32() == expected.asset
        && proved.binding == limbs(&expected.binding)
}

pub fn approval(context: &PoolContext, call: &SpendCall) -> Result<Hash, RequestError> {
    let spend = call.spend();
    let digest = |value: &Hex32| decode_digest(&value.0).map_err(|_| RequestError::MalformedCall);
    let statement = PublicStatement {
        root: digest(&spend.root)?,
        nullifiers: [digest(&spend.nullifiers[0])?, digest(&spend.nullifiers[1])?],
        commitments: [digest(&spend.commitments[0])?, digest(&spend.commitments[1])?],
        deposit: 0,
        withdrawal: spend.withdrawal.0,
        asset: KoalaBear::from_u32(spend.asset),
        binding: limbs(&binding(context, call)?),
    };
    Ok(keccak(&statement.to_bytes()))
}

impl Prover for SpendProver {
    type Error = ProofFailure;

    fn prove(&self, statement: &Statement, witness: &SpendWitness) -> Result<Vec<u8>, ProofFailure> {
        let spend = prover::prove(&Witness {
            inputs: witness.inputs.each_ref().map(|entry| input(witness, entry)),
            outputs: witness.outputs.each_ref().map(output),
            root: statement.root,
            withdrawal: statement.withdrawal,
            asset: witness.asset,
            binding: statement.binding,
        })
        .map_err(ProofFailure::Prover)?;
        if is_same(statement, &spend.statement) {
            Ok(spend.bytes)
        } else {
            Err(ProofFailure::StatementMismatch)
        }
    }
}
