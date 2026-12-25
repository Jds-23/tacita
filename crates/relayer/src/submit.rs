use core::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use api::ErrorCode;
use api::encoding::Hex32;
use api::pool::SpendCall;
use services::chain::{CHUNK_LEAVES, read_tree};
use services::rpc::{Rpc, RpcError, Simulation, decode_xdr, encode_xdr};
use services::xdr::{InvokeContractArgs, LedgerKey, ScAddress, SorobanAuthorizationEntry, SorobanTransactionData};
use sha2::{Digest as _, Sha256};
use tokio::sync::watch;

use crate::approval::approval;
use crate::channels::{Channel, Channels, Lease};
use crate::check::Rules;
use crate::claims::{CallHash, Claim, Claims, Keys, Outcome, Report};
use crate::limits::SponsorBudget;
use crate::network::{Acceptance, Finality, follow, read_accounts, send};
use crate::policy::Kind;
use crate::secret::Account;
use crate::transaction::{
    Body, BuildError, LIFETIME_SECONDS, Signed, build, invocation, now, pool_operation, relayer_authorization,
    reserve_chunk, sign, unsigned,
};

const SEQUENCE_ATTEMPTS: usize = 2;
const CHAIN_ATTEMPTS: usize = 3;
const ANSWER_WINDOW: Duration = Duration::from_secs(50);
const LEAVES_PER_SPEND: u32 = 3;
const STALE_SEQUENCE: &str = "TxBadSeq";
const TRAPPED: &str = "Trapped";
const OUTGROWN_RESOURCES: [&str; 2] = ["ResourceLimitExceeded", "InsufficientRefundableFee"];
const CONTRACT_ERROR: &str = "Error(Contract, #";
const POOL_UNKNOWN_ASSET: u32 = 3;
const POOL_EXPIRED: u32 = 9;
const POOL_UNKNOWN_ROOT: u32 = 10;
const POOL_NULLIFIER_SPENT: u32 = 12;
const POOL_DUPLICATE_COMMITMENT: u32 = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Code(ErrorCode),
    Rpc,
    Encoding,
    UnexpectedAuthorization,
    CostAboveLimit,
    SponsorLimit,
    Refused(&'static str),
    FailedOnChain(&'static str),
    NotIncluded,
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Code(code) => write!(formatter, "{code:?}"),
            Self::Rpc => formatter.write_str("rpc"),
            Self::Encoding => formatter.write_str("encoding"),
            Self::UnexpectedAuthorization => formatter.write_str("unexpected authorization"),
            Self::CostAboveLimit => formatter.write_str("cost above limit"),
            Self::SponsorLimit => formatter.write_str("sponsor limit"),
            Self::Refused(reason) => write!(formatter, "network refused: {reason}"),
            Self::FailedOnChain(reason) => write!(formatter, "failed on chain: {reason}"),
            Self::NotIncluded => formatter.write_str("not included"),
        }
    }
}

impl From<RpcError> for Failure {
    fn from(_: RpcError) -> Self {
        Self::Rpc
    }
}

impl From<BuildError> for Failure {
    fn from(_: BuildError) -> Self {
        Self::Encoding
    }
}

impl From<ErrorCode> for Failure {
    fn from(code: ErrorCode) -> Self {
        Self::Code(code)
    }
}

impl Failure {
    pub fn code(self) -> ErrorCode {
        match self {
            Self::Code(code) => code,
            Self::UnexpectedAuthorization | Self::CostAboveLimit | Self::FailedOnChain(_) => ErrorCode::SimulationFailed,
            Self::SponsorLimit => ErrorCode::RateLimited,
            Self::Encoding => ErrorCode::MalformedRequest,
            Self::Rpc | Self::Refused(_) | Self::NotIncluded => ErrorCode::Unavailable,
        }
    }
}

pub struct Relayer {
    pub rules: Rules,
    pub rpc: Rpc,
    pub pool: ScAddress,
    pub account: Account,
    pub channels: Channels,
    pub claims: Claims,
    pub sponsor: SponsorBudget,
    pub ledger: AtomicU32,
}

struct Priced {
    data: SorobanTransactionData,
    fee: u32,
}

struct Sending {
    signed: Signed,
    acceptance: Acceptance,
    reserved: u64,
    fee: u32,
    writable: Vec<LedgerKey>,
}

struct Approved {
    invocation: InvokeContractArgs,
    authorization: SorobanAuthorizationEntry,
}

struct Failed {
    reason: &'static str,
    writable: Vec<LedgerKey>,
}

impl Failed {
    fn is_outgrown(&self, data: &SorobanTransactionData) -> bool {
        let mut needed = data.resources.footprint.read_write.iter();
        OUTGROWN_RESOURCES.contains(&self.reason)
            || (self.reason == TRAPPED && needed.any(|key| !self.writable.contains(key)))
    }
}

pub fn call_hash(call: &SpendCall) -> Result<CallHash, ErrorCode> {
    let bytes = serde_json::to_vec(call).map_err(|_| ErrorCode::MalformedRequest)?;
    Ok(Sha256::digest(bytes).into())
}

fn contract_error(message: &str) -> ErrorCode {
    let number = message
        .split_once(CONTRACT_ERROR)
        .and_then(|(_, rest)| rest.split_once(')'))
        .and_then(|(number, _)| number.parse::<u32>().ok());
    match number {
        Some(POOL_UNKNOWN_ASSET) => ErrorCode::UnsupportedAsset,
        Some(POOL_EXPIRED) => ErrorCode::Expired,
        Some(POOL_UNKNOWN_ROOT) => ErrorCode::UnknownRoot,
        Some(POOL_NULLIFIER_SPENT) => ErrorCode::NullifierSpent,
        Some(POOL_DUPLICATE_COMMITMENT) => ErrorCode::DuplicateCommitment,
        _ => ErrorCode::SimulationFailed,
    }
}

impl Relayer {
    pub fn ledger(&self) -> Option<u32> {
        Some(self.ledger.load(Ordering::Relaxed)).filter(|ledger| *ledger > 0)
    }

    pub fn accept(self: &Arc<Self>, call: SpendCall) -> Result<watch::Receiver<Report>, ErrorCode> {
        let ledger = self.ledger().ok_or(ErrorCode::Unavailable)?;
        self.rules.check(&call, ledger)?;
        let keys = Keys::from(call.spend());
        match self.claims.claim(&keys, call_hash(&call)?)? {
            Claim::Known(report) => Ok(report),
            Claim::New(sender) => {
                let report = sender.subscribe();
                let relayer = Arc::clone(self);
                tokio::spawn(async move { relayer.process(call, keys, sender).await });
                Ok(report)
            }
        }
    }

    async fn process(&self, call: SpendCall, keys: Keys, sender: watch::Sender<Report>) {
        let kind = Kind::of(&call);
        let result = self.relay(&call, kind, &sender).await;
        match &result {
            Ok(_) => self.claims.settle(keys),
            Err(failure) => {
                services::log!(crate::SERVICE, "{} failed: {failure}", kind.name());
                self.claims.release(&keys);
            }
        }
        sender.send_modify(|report| report.outcome = Some(result.map_err(Failure::code)));
    }

    fn approve(&self, call: &SpendCall) -> Result<Approved, Failure> {
        let invocation = invocation(&self.pool, call)?;
        let approval = approval(&self.rules.context, call)?;
        let authorization = relayer_authorization(&invocation, &approval)?;
        Ok(Approved {
            invocation,
            authorization,
        })
    }

    async fn relay(&self, call: &SpendCall, kind: Kind, sender: &watch::Sender<Report>) -> Result<Hex32, Failure> {
        let approved = self.approve(call)?;
        let mut lease = self.channels.lease().await.ok_or(ErrorCode::Unavailable)?;
        let mut failed = None;
        for _ in 0..CHAIN_ATTEMPTS {
            let ledger = self.ledger().ok_or(ErrorCode::Unavailable)?;
            self.rules.check(call, ledger)?;
            let started = Instant::now();
            let last_ledger = call.spend().expiry_ledger;
            let sending = self
                .send(&approved, last_ledger, kind, &mut lease, failed.as_ref())
                .await?;
            let sent = started.elapsed();
            let hash = sending.signed.hash;
            if sending.acceptance == Acceptance::Accepted {
                sender.send_modify(|report| report.accepted = Some(hash));
            }
            let finality = follow(&self.rpc, &sending.signed).await;
            let channel = lease.channel();
            channel.sequence = match finality {
                Finality::Succeeded | Finality::Failed(_) => channel.sequence.map(|sequence| sequence + 1),
                Finality::Expired => None,
            };
            services::log!(
                crate::SERVICE,
                "{} {finality:?} fee_limit {} accepted_ms {} final_ms {}",
                kind.name(),
                sending.fee,
                sent.as_millis(),
                started.elapsed().as_millis()
            );
            match finality {
                Finality::Succeeded => return Ok(hash),
                Finality::Failed(reason) => {
                    failed = Some(Failed {
                        reason,
                        writable: sending.writable,
                    });
                }
                Finality::Expired => {
                    self.sponsor.refund(sending.reserved);
                    return Err(Failure::NotIncluded);
                }
            }
        }
        Err(Failure::NotIncluded)
    }

    async fn send(
        &self,
        approved: &Approved,
        last_ledger: u32,
        kind: Kind,
        lease: &mut Lease<'_>,
        failed: Option<&Failed>,
    ) -> Result<Sending, Failure> {
        let mut refused = "";
        for _ in 0..SEQUENCE_ATTEMPTS {
            let channel = lease.channel();
            let sequence = self.next_sequence(channel).await?;
            let priced = self.price(approved, kind, channel, sequence).await?;
            if let Some(failed) = failed
                && !failed.is_outgrown(&priced.data)
            {
                return Err(Failure::FailedOnChain(failed.reason));
            }
            let writable = priced.data.resources.footprint.read_write.to_vec();
            let deadline = now() + LIFETIME_SECONDS;
            let body = Body {
                operations: vec![pool_operation(
                    &self.account.id(),
                    approved.invocation.clone(),
                    Some(approved.authorization.clone()),
                )?],
                sequence,
                fee: priced.fee,
                last_ledger: Some(last_ledger),
                soroban: Some(priced.data),
            };
            let transaction = build(&channel.account.id(), body, deadline)?;
            let signers = [&channel.account, &self.account];
            let signed = sign(transaction, self.rules.context.network, deadline, &signers)?;
            let reserved = if kind == Kind::Transfer {
                u64::from(priced.fee)
            } else {
                0
            };
            if reserved > 0 && !self.sponsor.reserve(reserved) {
                return Err(Failure::SponsorLimit);
            }
            match send(&self.rpc, &signed).await {
                Ok(Acceptance::Refused(reason)) => {
                    self.sponsor.refund(reserved);
                    channel.sequence = None;
                    refused = reason;
                    if reason != STALE_SEQUENCE {
                        break;
                    }
                }
                Ok(acceptance) => {
                    return Ok(Sending {
                        signed,
                        acceptance,
                        reserved,
                        fee: priced.fee,
                        writable,
                    });
                }
                Err(error) => {
                    self.sponsor.refund(reserved);
                    return Err(error.into());
                }
            }
        }
        Err(Failure::Refused(refused))
    }

    async fn next_sequence(&self, channel: &mut Channel) -> Result<i64, Failure> {
        let current = match channel.sequence {
            Some(sequence) => sequence,
            None => {
                let accounts = read_accounts(&self.rpc, &[channel.account.id()]).await?;
                let account = accounts.into_iter().flatten().next().ok_or(Failure::Rpc)?;
                channel.sequence = Some(account.seq_num.0);
                account.seq_num.0
            }
        };
        current.checked_add(1).ok_or(Failure::Encoding)
    }

    async fn price(
        &self,
        approved: &Approved,
        kind: Kind,
        channel: &Channel,
        sequence: i64,
    ) -> Result<Priced, Failure> {
        let body = Body {
            operations: vec![pool_operation(&self.account.id(), approved.invocation.clone(), None)?],
            sequence,
            fee: self.rules.policy.inclusion_fee_stroops,
            last_ledger: None,
            soroban: None,
        };
        let probe = unsigned(build(&channel.account.id(), body, now() + LIFETIME_SECONDS)?);
        let encoded = encode_xdr(&probe)?;
        let (simulation, tree) = tokio::join!(self.rpc.simulate(&encoded), read_tree(&self.rpc, &self.pool));
        let mut data = accepted_simulation(&simulation?, &approved.authorization)?;
        let next_index = tree?.next_index;
        let in_flight = u32::from(self.rules.policy.channels) * LEAVES_PER_SPEND;
        if next_index % CHUNK_LEAVES + in_flight >= CHUNK_LEAVES {
            reserve_chunk(&mut data, &self.pool, next_index / CHUNK_LEAVES + 1)?;
        }
        let total = data
            .resource_fee
            .checked_add(i64::from(self.rules.policy.inclusion_fee_stroops))
            .and_then(|total| u32::try_from(total).ok())
            .ok_or(Failure::CostAboveLimit)?;
        if u64::from(total) > self.rules.policy.maximum_cost(kind) {
            return Err(Failure::CostAboveLimit);
        }
        Ok(Priced { data, fee: total })
    }
}

fn accepted_simulation(
    simulation: &Simulation,
    authorization: &SorobanAuthorizationEntry,
) -> Result<SorobanTransactionData, Failure> {
    if let Some(message) = &simulation.error {
        return Err(contract_error(message).into());
    }
    if simulation.restore_preamble.is_some() {
        return Err(ErrorCode::SimulationFailed.into());
    }
    let (Some(data), Some(minimum), Some([result])) = (
        &simulation.transaction_data,
        &simulation.min_resource_fee,
        simulation.results.as_deref(),
    ) else {
        return Err(Failure::Rpc);
    };
    let authorizations = result
        .auth
        .iter()
        .map(|entry| decode_xdr::<SorobanAuthorizationEntry>(entry))
        .collect::<Result<Vec<_>, _>>()?;
    if authorizations.as_slice() != core::slice::from_ref(authorization) {
        return Err(Failure::UnexpectedAuthorization);
    }
    let mut data: SorobanTransactionData = decode_xdr(data)?;
    let minimum: i64 = minimum.parse().map_err(|_| Failure::Rpc)?;
    data.resource_fee = data.resource_fee.max(minimum);
    Ok(data)
}

pub async fn answer(mut report: watch::Receiver<Report>) -> Outcome {
    let settled = tokio::time::timeout(ANSWER_WINDOW, report.wait_for(|report| report.outcome.is_some()))
        .await
        .map(|settled| settled.map(|report| *report));
    if let Ok(Ok(settled)) = settled {
        return settled.outcome.unwrap_or(Err(ErrorCode::Unavailable));
    }
    let latest = *report.borrow();
    latest
        .outcome
        .unwrap_or_else(|| latest.accepted.ok_or(ErrorCode::Unavailable))
}
