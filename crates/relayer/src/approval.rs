use api::ErrorCode;
use api::encoding::Hex32;
use api::pool::SpendCall;
use client::context::{PoolContext, keccak};
use client::note::asset_element;
use client::request::{SPEND_INPUTS, Statement, binding};
use client::wallet::SPEND_OUTPUTS;
use p3_field::PrimeField32;
use spec::hash::Digest;
use spec::note::{DIGEST_BYTES, decode_digest};
use statement::layout::PublicStatement;

const NO_DEPOSIT: u64 = 0;

fn digests<const COUNT: usize>(values: &[Hex32; COUNT]) -> Result<[Digest; COUNT], ErrorCode> {
    let decoded = values
        .iter()
        .map(|value| decode_digest(&value.0).map_err(|_| ErrorCode::MalformedRequest))
        .collect::<Result<Vec<_>, _>>()?;
    decoded.try_into().map_err(|_| ErrorCode::MalformedRequest)
}

pub fn approval(context: &PoolContext, call: &SpendCall) -> Result<[u8; DIGEST_BYTES], ErrorCode> {
    const { assert!(SPEND_INPUTS == statement::schedule::INPUT_NOTES) };
    const { assert!(SPEND_OUTPUTS as usize == statement::schedule::OUTPUT_NOTES) };
    let spend = call.spend();
    let [root] = digests(&[spend.root])?;
    let checked = Statement {
        root,
        nullifiers: digests(&spend.nullifiers)?,
        commitments: digests(&spend.commitments)?,
        withdrawal: spend.withdrawal.0,
        asset: spend.asset,
        binding: binding(context, call).map_err(|_| ErrorCode::MalformedRequest)?,
    };
    let public = PublicStatement {
        root: checked.root,
        nullifiers: checked.nullifiers,
        commitments: checked.commitments,
        deposit: NO_DEPOSIT,
        withdrawal: checked.withdrawal,
        asset: asset_element(checked.asset).ok_or(ErrorCode::UnsupportedAsset)?,
        binding: checked.binding_limbs(),
    };
    let encoded: Vec<u8> = public
        .to_elements()
        .iter()
        .flat_map(|element| element.as_canonical_u32().to_le_bytes())
        .collect();
    Ok(keccak(&encoded))
}
