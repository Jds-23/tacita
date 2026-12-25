use core::time::Duration;

use crate::chain::{CATCH_UP_ATTEMPTS, CATCH_UP_DELAY};
use crate::rpc::{Rpc, RpcError, SendStatus, TransactionReply, TransactionStatus, decode_xdr, encode_xdr};
use api::encoding::Hex32;
use stellar_xdr::{
    AccountEntry, AccountId, LedgerEntryData, LedgerKey, LedgerKeyAccount, OperationResult, OperationResultTr,
    TransactionResult, TransactionResultResult,
};

use crate::transaction::{LIFETIME_SECONDS, Signed};

const SEND_WINDOW: Duration = Duration::from_secs(30);
const RETRY_DELAY: Duration = Duration::from_millis(1500);
const FOLLOW_DELAY: Duration = Duration::from_millis(1000);
const QUEUE_FULL: &str = "queue is full";
const NOT_SENT: &str = "no RPC server answers";
const RETENTION_SECONDS: u64 = 7 * 24 * 60 * 60;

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
    let mut trouble = QUEUE_FULL;
    loop {
        match rpc.pin().await {
            Ok(server) => match server.send(&encoded).await {
                Ok(sent) => match sent.status {
                    SendStatus::Pending | SendStatus::Duplicate => return Ok(Acceptance::Accepted),
                    SendStatus::Error if may_be_pending => return Ok(Acceptance::Unknown),
                    SendStatus::Error => return Ok(Acceptance::Refused(result_name(sent.error_result_xdr.as_deref()))),
                    SendStatus::TryAgainLater => trouble = QUEUE_FULL,
                },
                Err(_) => may_be_pending = true,
            },
            Err(_) => trouble = NOT_SENT,
        }
        if started.elapsed() >= SEND_WINDOW {
            return Ok(if may_be_pending {
                Acceptance::Unknown
            } else {
                Acceptance::Refused(trouble)
            });
        }
        tokio::time::sleep(RETRY_DELAY).await;
    }
}

fn closed_at(reply: &TransactionReply) -> u64 {
    reply.latest_ledger_close_time.parse().unwrap_or(0)
}

fn landed(reply: &TransactionReply) -> Option<Finality> {
    match reply.status {
        TransactionStatus::Success => Some(Finality::Succeeded),
        TransactionStatus::Failed => Some(Finality::Failed(result_name(reply.result_xdr.as_deref()))),
        TransactionStatus::NotFound => None,
    }
}

fn proves_expiry(reply: &TransactionReply, deadline: u64) -> bool {
    let oldest = reply.oldest_ledger_close_time.as_deref();
    let holds_lifetime = oldest
        .and_then(|oldest| oldest.parse::<u64>().ok())
        .is_some_and(|oldest| oldest <= deadline.saturating_sub(LIFETIME_SECONDS));
    let closed = closed_at(reply);
    closed > deadline && (holds_lifetime || closed > deadline.saturating_add(RETENTION_SECONDS))
}

async fn settle_expiry(rpc: &Rpc, hash: &str, deadline: u64) -> Option<Finality> {
    let mut is_expired = false;
    let mut may_still_land = false;
    for server in rpc.reachable().await {
        let Ok(reply) = server.transaction(hash).await else {
            continue;
        };
        if let Some(finality) = landed(&reply) {
            return Some(finality);
        }
        is_expired |= proves_expiry(&reply, deadline);
        may_still_land |= closed_at(&reply) <= deadline;
    }
    (is_expired && !may_still_land).then_some(Finality::Expired)
}

pub async fn follow(rpc: &Rpc, transaction: &Hex32, deadline: u64) -> Finality {
    let hash = transaction.to_string();
    loop {
        if let Ok(reply) = rpc.transaction(&hash).await {
            let mut finality = landed(&reply);
            if finality.is_none() && closed_at(&reply) > deadline {
                finality = settle_expiry(rpc, &hash, deadline).await;
            }
            if let Some(finality) = finality {
                return finality;
            }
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
    let newest_seen = rpc.highest_ledger();
    for _ in 0..CATCH_UP_ATTEMPTS {
        let entries = rpc.entries(&keys).await?;
        if entries.ledger >= newest_seen {
            let account = |key| match entries.get(key) {
                Some(LedgerEntryData::Account(account)) => Some(account.clone()),
                _ => None,
            };
            return Ok(keys.iter().map(account).collect());
        }
        tokio::time::sleep(CATCH_UP_DELAY).await;
    }
    Err(RpcError::Behind)
}
