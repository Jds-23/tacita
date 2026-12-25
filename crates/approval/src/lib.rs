#![forbid(unsafe_code)]

use api::encoding::Hex32;
use api::pool::SpendCall;
use client::context::{PoolContext, keccak};
use client::request::{RequestError, binding, limbs};
use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::KoalaBear;
use spec::binding::Hash;
use spec::note::decode_digest;
use statement::layout::PublicStatement;

pub fn public_statement(context: &PoolContext, call: &SpendCall) -> Result<PublicStatement, RequestError> {
    let spend = call.spend();
    let digest = |value: &Hex32| decode_digest(&value.0).map_err(|_| RequestError::MalformedCall);
    Ok(PublicStatement {
        root: digest(&spend.root)?,
        nullifiers: [digest(&spend.nullifiers[0])?, digest(&spend.nullifiers[1])?],
        commitments: [digest(&spend.commitments[0])?, digest(&spend.commitments[1])?],
        deposit: 0,
        withdrawal: spend.withdrawal.0,
        asset: KoalaBear::from_u32(spend.asset),
        binding: limbs(&binding(context, call)?),
    })
}

pub fn approval(context: &PoolContext, call: &SpendCall) -> Result<Hash, RequestError> {
    Ok(keccak(&public_statement(context, call)?.to_bytes()))
}
