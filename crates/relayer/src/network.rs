use core::time::Duration;

use services::rpc::{Rpc, RpcError, SendStatus, TransactionStatus, decode_xdr, encode_xdr};
use services::xdr::{
    AccountEntry, AccountId, LedgerEntryData, LedgerKey, LedgerKeyAccount, OperationResult, OperationResultTr,
    TransactionResult, TransactionResultResult,
};

use crate::transaction::{Signed, now};

const SEND_WINDOW: Duration = Duration::from_secs(30);
const RETRY_DELAY: Duration = Duration::from_millis(1500);
const FOLLOW_DELAY: Duration = Duration::from_millis(1000);
const CLOCK_SKEW_SECONDS: u64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acceptance {
    Accepted,
    Unknown,
    Refused(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finality {
    Succeeded,
    Failed(&'static str),
    Expired,
}

fn result_name(text: Option<&str>) -> &'static str {
    text.and_then(|text| decode_xdr::<TransactionResult>(text).ok())
        .map_or("unknown", |result| outcome_name(&result.result))
}

fn outcome_name(result: &TransactionResultResult) -> &'static str {
    match result {
        TransactionResultResult::TxFailed(operations) => match operations.first() {
            Some(OperationResult::OpInner(OperationResultTr::InvokeHostFunction(inner))) => inner.name(),
            _ => result.name(),
        },
        _ => result.name(),
    }
}

pub async fn send(rpc: &Rpc, signed: &Signed) -> Result<Acceptance, RpcError> {
    let encoded = encode_xdr(&signed.envelope)?;
    let started = tokio::time::Instant::now();
    let mut may_be_pending = false;
    loop {
        match rpc.send(&encoded).await {
            Ok(sent) => match sent.status {
                SendStatus::Pending | SendStatus::Duplicate => return Ok(Acceptance::Accepted),
                SendStatus::Error if may_be_pending => return Ok(Acceptance::Unknown),
                SendStatus::Error => return Ok(Acceptance::Refused(result_name(sent.error_result_xdr.as_deref()))),
                SendStatus::TryAgainLater => {}
            },
            Err(_) => may_be_pending = true,
        }
        if started.elapsed() >= SEND_WINDOW {
            return Ok(if may_be_pending {
                Acceptance::Unknown
            } else {
                Acceptance::Refused("queue is full")
            });
        }
        tokio::time::sleep(RETRY_DELAY).await;
    }
}

pub async fn follow(rpc: &Rpc, signed: &Signed) -> Finality {
    let hash = signed.hash.to_string();
    loop {
        if let Ok(reply) = rpc.transaction(&hash).await {
            match reply.status {
                TransactionStatus::Success => return Finality::Succeeded,
                TransactionStatus::Failed => return Finality::Failed(result_name(reply.result_xdr.as_deref())),
                TransactionStatus::NotFound => {
                    let closed: u64 = reply.latest_ledger_close_time.parse().unwrap_or(0);
                    if closed > signed.deadline {
                        return Finality::Expired;
                    }
                }
            }
        }
        if now() > signed.deadline.saturating_add(CLOCK_SKEW_SECONDS) {
            return Finality::Expired;
        }
        tokio::time::sleep(FOLLOW_DELAY).await;
    }
}

fn account_key(account: &AccountId) -> LedgerKey {
    LedgerKey::Account(LedgerKeyAccount {
        account_id: account.clone(),
    })
}

pub async fn read_accounts(rpc: &Rpc, accounts: &[AccountId]) -> Result<Vec<Option<AccountEntry>>, RpcError> {
    let keys: Vec<_> = accounts.iter().map(account_key).collect();
    let entries = rpc.entries(&keys).await?;
    Ok(keys
        .iter()
        .map(|key| match entries.get(key) {
            Some(LedgerEntryData::Account(account)) => Some(account.clone()),
            _ => None,
        })
        .collect())
}
