use std::time::{SystemTime, UNIX_EPOCH};

use api::encoding::Hex32;
use services::call::bytes;
pub use services::call::{BuildError, invocation};
use services::chain::leaves_key;
use services::xdr::{
    AccountId, HostFunction, InvokeContractArgs, InvokeHostFunctionOp, LedgerBounds, Memo, MuxedAccount, Operation,
    OperationBody, Preconditions, PreconditionsV2, PublicKey, ScAddress, SequenceNumber, SorobanAuthorizationEntry,
    SorobanAuthorizedFunction, SorobanAuthorizedInvocation, SorobanCredentials, SorobanTransactionData, TimeBounds,
    TimePoint, Transaction, TransactionEnvelope, TransactionExt, TransactionV1Envelope, VecM,
};

use crate::secret::Account;

pub const LIFETIME_SECONDS: u64 = 90;
const CHUNK_WRITE_BYTES: u32 = 2_400;
const HEADROOM_INSTRUCTIONS: u32 = 2_000_000;
const HEADROOM_FEE_STROOPS: i64 = 10_000;
const CHUNK_INSTRUCTIONS: u32 = 3_000_000;
const CHUNK_FEE_STROOPS: i64 = 4_400_000;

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

fn enlarge(data: &mut SorobanTransactionData, instructions: u32, fee: i64) -> Result<(), BuildError> {
    let resources = &mut data.resources;
    resources.instructions = resources.instructions.checked_add(instructions).ok_or(BuildError)?;
    data.resource_fee = data.resource_fee.checked_add(fee).ok_or(BuildError)?;
    Ok(())
}

pub fn allow_other_insertions(data: &mut SorobanTransactionData) -> Result<(), BuildError> {
    enlarge(data, HEADROOM_INSTRUCTIONS, HEADROOM_FEE_STROOPS)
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
    enlarge(data, CHUNK_INSTRUCTIONS, CHUNK_FEE_STROOPS)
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
