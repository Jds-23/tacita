use api::ErrorCode;
use api::encoding::Hex32;
use api::pool::{Order, Spend, SpendCall};
use client::context::{PoolContext, StellarAddress};
use services::deployment::Deployment;
use spec::note::{PRIVATE_ASSET, decode_digest};
use stellar_strkey::Strkey;

use crate::policy::{Kind, Policy};

pub const MINIMUM_REMAINING_LEDGERS: u32 = 4;
pub const MAXIMUM_PROOF_BYTES: usize = 120 << 10;
const ENVELOPE_BYTES: usize = 1217;
const HOP_BYTES: usize = 32;
const MINIMUM_HOPS: usize = 2;
const MAXIMUM_HOPS: usize = 4;

pub struct Rules {
    pub deployment: Deployment,
    pub context: PoolContext,
    pub policy: Policy,
    pub relayer: String,
}

fn canonical(digests: &[&Hex32]) -> Result<(), ErrorCode> {
    for digest in digests {
        let _ = decode_digest(&digest.0).map_err(|_| ErrorCode::MalformedRequest)?;
    }
    Ok(())
}

fn require(condition: bool, code: ErrorCode) -> Result<(), ErrorCode> {
    if condition { Ok(()) } else { Err(code) }
}

fn contract_id(text: &str) -> Option<[u8; HOP_BYTES]> {
    match Strkey::from_string(text) {
        Ok(Strkey::Contract(contract)) => Some(contract.0),
        _ => None,
    }
}

impl Rules {
    pub fn check(&self, call: &SpendCall, ledger: u32) -> Result<(), ErrorCode> {
        let spend = call.spend();
        let [first, second] = &spend.nullifiers;
        let [change, payment] = &spend.commitments;
        canonical(&[&spend.root, first, second, change, payment])?;
        require(first != second, ErrorCode::MalformedRequest)?;
        require(change != payment, ErrorCode::DuplicateCommitment)?;
        require(
            !spend.proof.0.is_empty() && spend.proof.0.len() <= MAXIMUM_PROOF_BYTES,
            ErrorCode::MalformedRequest,
        )?;
        require(spend.relayer == self.relayer, ErrorCode::MalformedRequest)?;
        require(
            spend.expiry_ledger >= ledger.saturating_add(MINIMUM_REMAINING_LEDGERS),
            ErrorCode::Expired,
        )?;
        require(
            spend.expiry_ledger <= ledger.saturating_add(self.policy.quote_ledgers + MINIMUM_REMAINING_LEDGERS),
            ErrorCode::MalformedRequest,
        )?;
        match call {
            SpendCall::Transfer { envelopes, .. } => {
                require(
                    spend.withdrawal.0 == 0 && spend.fee.0 == 0 && spend.asset == PRIVATE_ASSET,
                    ErrorCode::MalformedRequest,
                )?;
                require(
                    envelopes.iter().all(|envelope| envelope.0.len() == ENVELOPE_BYTES),
                    ErrorCode::MalformedRequest,
                )
            }
            SpendCall::Withdraw { recipient, .. } => {
                self.check_payment(spend, Kind::Withdraw)?;
                let recipient = StellarAddress::parse(recipient).map_err(|_| ErrorCode::MalformedRequest)?;
                require(recipient != self.context.pool, ErrorCode::MalformedRequest)
            }
            SpendCall::Swap { order, .. } => {
                self.check_payment(spend, Kind::Swap)?;
                self.check_order(spend, order)
            }
        }
    }

    fn check_payment(&self, spend: &Spend, kind: Kind) -> Result<(), ErrorCode> {
        let asset = self.deployment.asset(spend.asset).ok_or(ErrorCode::UnsupportedAsset)?;
        let fee = self.policy.fee(kind, asset).ok_or(ErrorCode::UnsupportedAsset)?;
        require(spend.fee.0 >= fee, ErrorCode::FeeTooLow)?;
        require(spend.fee.0 < spend.withdrawal.0, ErrorCode::MalformedRequest)
    }

    fn check_order(&self, spend: &Spend, order: &Order) -> Result<(), ErrorCode> {
        canonical(&[&order.inner_out])?;
        let sold = self.deployment.asset(spend.asset).ok_or(ErrorCode::UnsupportedAsset)?;
        let bought = self
            .deployment
            .asset(order.asset_out)
            .ok_or(ErrorCode::UnsupportedAsset)?;
        require(sold.id != bought.id, ErrorCode::MalformedRequest)?;
        require(order.minimum_out.0 > 0, ErrorCode::MalformedRequest)?;
        require(order.adapter == self.deployment.adapter, ErrorCode::MalformedRequest)?;
        let (hops, rest) = order.route.0.as_chunks::<HOP_BYTES>();
        require(
            rest.is_empty() && (MINIMUM_HOPS..=MAXIMUM_HOPS).contains(&hops.len()),
            ErrorCode::MalformedRequest,
        )?;
        require(
            hops.first().copied() == contract_id(&sold.contract)
                && hops.last().copied() == contract_id(&bought.contract),
            ErrorCode::MalformedRequest,
        )
    }
}
