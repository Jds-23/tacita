use core::fmt;

use api::encoding::{Hex32, HexBytes};
use api::pool::{Order, Spend, SpendCall};
use stellar_xdr::{self as xdr, InvokeContractArgs, ScAddress, ScMap, ScVal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildError;

impl fmt::Display for BuildError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("cannot encode the transaction")
    }
}

impl std::error::Error for BuildError {}

impl From<xdr::Error> for BuildError {
    fn from(_: xdr::Error) -> Self {
        Self
    }
}

impl From<()> for BuildError {
    fn from((): ()) -> Self {
        Self
    }
}

pub fn bytes(value: &[u8]) -> Result<ScVal, BuildError> {
    Ok(ScVal::Bytes(value.to_vec().try_into()?))
}

fn pair(values: &[Hex32; 2]) -> Result<ScVal, BuildError> {
    tuple(vec![bytes(&values[0].0)?, bytes(&values[1].0)?])
}

fn tuple(values: Vec<ScVal>) -> Result<ScVal, BuildError> {
    Ok(ScVal::Vec(Some(xdr::ScVec(values.try_into()?))))
}

fn address(text: &str) -> Result<ScVal, BuildError> {
    Ok(ScVal::Address(text.parse::<ScAddress>()?))
}

fn structure(fields: Vec<(&str, ScVal)>) -> Result<ScVal, BuildError> {
    let entries = fields
        .into_iter()
        .map(|(name, value)| Ok((ScVal::Symbol(name.try_into()?), value)))
        .collect::<Result<Vec<_>, BuildError>>()?;
    Ok(ScVal::Map(Some(ScMap::sorted_from(entries)?)))
}

fn spend_value(spend: &Spend) -> Result<ScVal, BuildError> {
    structure(vec![
        ("proof", bytes(&spend.proof.0)?),
        ("root", bytes(&spend.root.0)?),
        ("nullifiers", pair(&spend.nullifiers)?),
        ("commitments", pair(&spend.commitments)?),
        ("withdrawal", ScVal::U64(spend.withdrawal.0)),
        ("asset", ScVal::U32(spend.asset)),
        ("expiry_ledger", ScVal::U32(spend.expiry_ledger)),
        ("relayer", address(&spend.relayer)?),
        ("fee", ScVal::U64(spend.fee.0)),
    ])
}

fn order_value(order: &Order) -> Result<ScVal, BuildError> {
    structure(vec![
        ("adapter", address(&order.adapter)?),
        ("asset_out", ScVal::U32(order.asset_out)),
        ("minimum_out", ScVal::U64(order.minimum_out.0)),
        ("inner_out", bytes(&order.inner_out.0)?),
        ("route", bytes(&order.route.0)?),
    ])
}

fn envelopes_value(envelopes: &[HexBytes; 2]) -> Result<ScVal, BuildError> {
    tuple(vec![bytes(&envelopes[0].0)?, bytes(&envelopes[1].0)?])
}

pub fn invocation(pool: &ScAddress, call: &SpendCall) -> Result<InvokeContractArgs, BuildError> {
    let (function, argument) = match call {
        SpendCall::Transfer { envelopes, .. } => ("transfer", envelopes_value(envelopes)?),
        SpendCall::Withdraw { recipient, .. } => ("withdraw", address(recipient)?),
        SpendCall::Swap { order, .. } => ("swap", order_value(order)?),
    };
    Ok(InvokeContractArgs {
        contract_address: pool.clone(),
        function_name: function.try_into()?,
        args: vec![spend_value(call.spend())?, argument].try_into()?,
    })
}
