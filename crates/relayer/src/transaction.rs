use core::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use api::encoding::{Hex32, HexBytes};
use api::pool::{Order, Spend, SpendCall};
use services::chain::leaves_key;
use services::xdr::{
    self, AccountId, HostFunction, InvokeContractArgs, InvokeHostFunctionOp, LedgerBounds, Memo, MuxedAccount,
    Operation, OperationBody, Preconditions, PreconditionsV2, PublicKey, ScAddress, ScMap, ScVal, SequenceNumber,
    SorobanAuthorizationEntry, SorobanAuthorizedFunction, SorobanAuthorizedInvocation, SorobanCredentials,
    SorobanTransactionData, TimeBounds, TimePoint, Transaction, TransactionEnvelope, TransactionExt,
    TransactionV1Envelope, VecM,
};

use crate::secret::Account;

pub const LIFETIME_SECONDS: u64 = 90;
const CHUNK_WRITE_BYTES: u32 = 2_400;
const CHUNK_FEE_STROOPS: i64 = 400_000;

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

pub struct Signed {
    pub envelope: TransactionEnvelope,
    pub hash: Hex32,
    pub deadline: u64,
}

pub struct Body {
    pub operations: Vec<Operation>,
    pub sequence: i64,
    pub fee: u32,
    pub last_ledger: Option<u32>,
    pub soroban: Option<SorobanTransactionData>,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

pub fn muxed(account: &AccountId) -> MuxedAccount {
    let AccountId(PublicKey::PublicKeyTypeEd25519(key)) = account;
    MuxedAccount::Ed25519(key.clone())
}

fn bytes(value: &[u8]) -> Result<ScVal, BuildError> {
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

pub fn relayer_authorization(
    invocation: &InvokeContractArgs,
    approval: &[u8; 32],
) -> Result<SorobanAuthorizationEntry, BuildError> {
    let approved = InvokeContractArgs {
        args: vec![bytes(approval)?].try_into()?,
        ..invocation.clone()
    };
    Ok(SorobanAuthorizationEntry {
        credentials: SorobanCredentials::SourceAccount,
        root_invocation: SorobanAuthorizedInvocation {
            function: SorobanAuthorizedFunction::ContractFn(approved),
            sub_invocations: VecM::default(),
        },
    })
}

pub fn pool_operation(
    relayer: &AccountId,
    invocation: InvokeContractArgs,
    authorization: Option<SorobanAuthorizationEntry>,
) -> Result<Operation, BuildError> {
    let auth: Vec<_> = authorization.into_iter().collect();
    Ok(Operation {
        source_account: Some(muxed(relayer)),
        body: OperationBody::InvokeHostFunction(InvokeHostFunctionOp {
            host_function: HostFunction::InvokeContract(invocation),
            auth: auth.try_into()?,
        }),
    })
}

pub fn reserve_chunk(data: &mut SorobanTransactionData, pool: &ScAddress, chunk: u32) -> Result<(), BuildError> {
    let key = leaves_key(pool, chunk).map_err(|_| BuildError)?;
    let mut writable = data.resources.footprint.read_write.to_vec();
    if writable.contains(&key) {
        return Ok(());
    }
    writable.push(key);
    data.resources.footprint.read_write = writable.try_into()?;
    data.resources.write_bytes = data
        .resources
        .write_bytes
        .checked_add(CHUNK_WRITE_BYTES)
        .ok_or(BuildError)?;
    data.resource_fee = data.resource_fee.checked_add(CHUNK_FEE_STROOPS).ok_or(BuildError)?;
    Ok(())
}

pub fn build(source: &AccountId, body: Body, deadline: u64) -> Result<Transaction, BuildError> {
    let ledger_bounds = body.last_ledger.map(|last| LedgerBounds {
        min_ledger: 0,
        max_ledger: last.saturating_add(1),
    });
    Ok(Transaction {
        source_account: muxed(source),
        fee: body.fee,
        seq_num: SequenceNumber(body.sequence),
        cond: Preconditions::V2(PreconditionsV2 {
            time_bounds: Some(TimeBounds {
                min_time: TimePoint(0),
                max_time: TimePoint(deadline),
            }),
            ledger_bounds,
            ..PreconditionsV2::default()
        }),
        memo: Memo::None,
        operations: body.operations.try_into()?,
        ext: body.soroban.map_or(TransactionExt::V0, TransactionExt::V1),
    })
}

pub fn unsigned(transaction: Transaction) -> TransactionEnvelope {
    TransactionEnvelope::Tx(TransactionV1Envelope {
        tx: transaction,
        signatures: VecM::default(),
    })
}

pub fn sign(
    transaction: Transaction,
    network: [u8; 32],
    deadline: u64,
    signers: &[&Account],
) -> Result<Signed, BuildError> {
    let hash = transaction.hash(network)?;
    let signatures: Vec<_> = signers.iter().map(|signer| signer.sign(&hash)).collect();
    Ok(Signed {
        envelope: TransactionEnvelope::Tx(TransactionV1Envelope {
            tx: transaction,
            signatures: signatures.try_into()?,
        }),
        hash: Hex32(hash),
        deadline,
    })
}
