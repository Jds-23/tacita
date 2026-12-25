use core::fmt;
use core::time::Duration;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use api::ErrorCode;
use api::encoding::{Amount, Hex32};
use api::faucet::FaucetStatus;
use services::account::Account;
use services::call::{BuildError, bytes};
use services::chain::{CHUNK_LEAVES, simulate_with_tree};
use services::limits::RateLimit;
use services::network::{Acceptance, Finality, follow, read_accounts, send};
use services::rpc::{Rpc, RpcError, encode_xdr};
use services::simulation::{SimulationError, accepted_simulation};
use services::transaction::{
    Body, LIFETIME_SECONDS, allow_other_insertions, build, now, pool_operation, reserve_chunk, sign, unsigned,
};
use services::xdr::{
    AccountEntry, Int128Parts, InvokeContractArgs, ScAddress, ScVal, SorobanAuthorizationEntry,
    SorobanAuthorizedFunction, SorobanAuthorizedInvocation, SorobanCredentials, SorobanTransactionData, VecM,
};
use tokio::sync::watch;

use crate::SERVICE;
use crate::friendbot::Friendbot;
use crate::journal::{Journal, JournalError};
use crate::policy::Policy;

pub const AMOUNT_STROOPS: u64 = 1_000_000_000;
const ANSWER_WINDOW: Duration = Duration::from_secs(15);
const CHAIN_ATTEMPTS: usize = 3;
const STALE_SEQUENCE: &str = "TxBadSeq";
const SEQUENCE_PAUSE: Duration = Duration::from_secs(2);
const LEAVES_IN_FLIGHT: u32 = 12;
const FUNDING_ATTEMPTS: usize = 24;
const FUNDING_PAUSE: Duration = Duration::from_millis(1500);
const BALANCE_PERIOD: Duration = Duration::from_secs(10);
const BALANCE_RETRY: Duration = Duration::from_secs(2);
const UNKNOWN_BALANCE: u64 = u64::MAX;

type Outcome = Result<Hex32, ErrorCode>;
type Report = watch::Sender<Option<Outcome>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Code(ErrorCode),
    Rpc,
    Encoding,
    UnexpectedAuthorization,
    CostAboveLimit,
    Empty,
    Journal,
    Refused(&'static str),
    FailedOnChain(&'static str),
    NotIncluded,
    Stopping,
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Code(code) => write!(formatter, "{code:?}"),
            Self::Rpc => formatter.write_str("rpc"),
            Self::Encoding => formatter.write_str("encoding"),
            Self::UnexpectedAuthorization => formatter.write_str("unexpected authorization"),
            Self::CostAboveLimit => formatter.write_str("cost above limit"),
            Self::Empty => formatter.write_str("the faucet account is empty"),
            Self::Journal => formatter.write_str("deposit journal"),
            Self::Refused(reason) => write!(formatter, "network refused: {reason}"),
            Self::FailedOnChain(reason) => write!(formatter, "failed on chain: {reason}"),
            Self::NotIncluded => formatter.write_str("not included"),
            Self::Stopping => formatter.write_str("stopping"),
        }
    }
}

impl std::error::Error for Failure {}

impl From<RpcError> for Failure {
    fn from(_: RpcError) -> Self {
        Self::Rpc
    }
}

impl From<JournalError> for Failure {
    fn from(_: JournalError) -> Self {
        Self::Journal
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

impl From<SimulationError> for Failure {
    fn from(error: SimulationError) -> Self {
        match error {
            SimulationError::Refused(code) => Self::Code(code),
            SimulationError::Rpc => Self::Rpc,
            SimulationError::UnexpectedAuthorization => Self::UnexpectedAuthorization,
        }
    }
}

impl Failure {
    fn code(self) -> ErrorCode {
        match self {
            Self::Code(code) => code,
            Self::UnexpectedAuthorization | Self::CostAboveLimit | Self::FailedOnChain(_) => {
                ErrorCode::SimulationFailed
            }
            Self::Encoding => ErrorCode::MalformedRequest,
            Self::Rpc | Self::Empty | Self::Journal | Self::Refused(_) | Self::NotIncluded | Self::Stopping => {
                ErrorCode::Unavailable
            }
        }
    }
}

pub struct Faucet {
    pub account: Account,
    pub network: [u8; 32],
    pub pool: ScAddress,
    pub token: ScAddress,
    pub asset: u32,
    pub policy: Policy,
    pub rpc: Rpc,
    pub friendbot: Friendbot,
    pub journal: Journal,
    pub clients: RateLimit,
    pub state: State,
}

#[derive(Default)]
pub struct State {
    turn: tokio::sync::Mutex<()>,
    waiting: Mutex<HashMap<Hex32, watch::Receiver<Option<Outcome>>>>,
    balance: AtomicU64,
    is_stopping: AtomicBool,
}

struct Deposit {
    invocation: InvokeContractArgs,
    authorization: SorobanAuthorizationEntry,
}

impl Faucet {
    pub fn status(&self) -> Result<FaucetStatus, ErrorCode> {
        let balance = self.state.balance.load(Ordering::Relaxed);
        if balance == UNKNOWN_BALANCE {
            return Err(ErrorCode::Unavailable);
        }
        let used = self.journal.today().map_err(|_| ErrorCode::Unavailable)?;
        let allowed = self.policy.deposits_per_day.total.saturating_sub(used);
        Ok(FaucetStatus {
            network: Hex32(self.network),
            pool: self.pool.to_string(),
            account: self.account.address(),
            asset: self.asset,
            amount: Amount(AMOUNT_STROOPS),
            remaining: allowed.min(self.policy.affordable(balance)),
        })
    }

    pub async fn give(self: &Arc<Self>, inner: Hex32, client: IpAddr) -> Outcome {
        let mut report = self.join(inner, client)?;
        let decided = tokio::time::timeout(ANSWER_WINDOW, report.wait_for(Option::is_some)).await;
        match decided {
            Ok(Ok(outcome)) => outcome.unwrap_or(Err(ErrorCode::Unavailable)),
            Ok(Err(_)) | Err(_) => Err(ErrorCode::Unavailable),
        }
    }

    fn join(self: &Arc<Self>, inner: Hex32, client: IpAddr) -> Result<watch::Receiver<Option<Outcome>>, ErrorCode> {
        let mut waiting = self.state.waiting.lock().map_err(|_| ErrorCode::Unavailable)?;
        if let Some(report) = waiting.get(&inner) {
            return Ok(report.clone());
        }
        if let Some(transaction) = self.journal.paid(&inner).map_err(|_| ErrorCode::Unavailable)? {
            return Ok(watch::channel(Some(Ok(transaction))).1);
        }
        let is_open = self.has_deposits_left().map_err(|_| ErrorCode::Unavailable)? && self.clients.has_room(client);
        if !is_open || waiting.len() >= self.policy.waiting {
            return Err(ErrorCode::RateLimited);
        }
        let (sender, report) = watch::channel(None);
        waiting.insert(inner, report.clone());
        let faucet = Arc::clone(self);
        tokio::spawn(async move {
            let outcome = faucet.pay(inner, client, &sender).await;
            if let Err(failure) = &outcome {
                services::log!(SERVICE, "deposit failed: {failure}");
            }
            if let Ok(mut waiting) = faucet.state.waiting.lock() {
                waiting.remove(&inner);
            }
            sender.send_replace(Some(outcome.map_err(Failure::code)));
        });
        Ok(report)
    }

    async fn pay(&self, inner: Hex32, client: IpAddr, report: &Report) -> Result<Hex32, Failure> {
        let _turn = self.state.turn.lock().await;
        if let Some(transaction) = self.journal.paid(&inner)? {
            return Ok(transaction);
        }
        let deposit = self.deposit(&inner)?;
        let mut failure = Failure::NotIncluded;
        for attempt in 0..CHAIN_ATTEMPTS {
            if self.state.is_stopping.load(Ordering::Relaxed) {
                return Err(Failure::Stopping);
            }
            if attempt == 0 {
                self.require_funds().await?;
            }
            let account = self.read_account().await?.ok_or(Failure::Empty)?;
            let data = self.price(&deposit, &account).await?;
            if attempt == 0 {
                self.admit(client)?;
            }
            match self.submit(&inner, &deposit, &account, data, report).await {
                Ok((transaction, Finality::Succeeded)) => {
                    self.record(self.journal.landed(&inner));
                    return Ok(transaction);
                }
                Ok((_, Finality::Failed(reason))) => failure = Failure::FailedOnChain(reason),
                Ok((_, Finality::Expired)) => failure = Failure::NotIncluded,
                Err(Failure::Refused(STALE_SEQUENCE)) => {
                    failure = Failure::Refused(STALE_SEQUENCE);
                    tokio::time::sleep(SEQUENCE_PAUSE).await;
                }
                Err(error) => return Err(error),
            }
            report.send_replace(None);
            self.journal.forget(&inner)?;
        }
        Err(failure)
    }

    fn record(&self, saved: Result<(), JournalError>) {
        if let Err(error) = saved {
            services::log!(SERVICE, "{error}");
        }
    }

    fn has_deposits_left(&self) -> Result<bool, JournalError> {
        Ok(self.journal.today()? < self.policy.deposits_per_day.total)
    }

    fn admit(&self, client: IpAddr) -> Result<(), Failure> {
        let is_allowed = self.has_deposits_left()? && self.clients.admit(client);
        is_allowed.then_some(()).ok_or(ErrorCode::RateLimited.into())
    }

    fn deposit(&self, inner: &Hex32) -> Result<Deposit, Failure> {
        let from = ScAddress::Account(self.account.id());
        let arguments = vec![
            ScVal::Address(from.clone()),
            ScVal::U32(self.asset),
            ScVal::U64(AMOUNT_STROOPS),
            bytes(&inner.0)?,
        ];
        let payment = vec![
            ScVal::Address(from),
            ScVal::Address(self.pool.clone()),
            ScVal::I128(Int128Parts {
                hi: 0,
                lo: AMOUNT_STROOPS,
            }),
        ];
        let call = |contract: &ScAddress, function: &str, arguments: Vec<ScVal>| {
            Ok::<_, BuildError>(InvokeContractArgs {
                contract_address: contract.clone(),
                function_name: function.try_into()?,
                args: arguments.try_into()?,
            })
        };
        let invocation = call(&self.pool, "deposit", arguments)?;
        let transfer = SorobanAuthorizedInvocation {
            function: SorobanAuthorizedFunction::ContractFn(call(&self.token, "transfer", payment)?),
            sub_invocations: VecM::default(),
        };
        let authorization = SorobanAuthorizationEntry {
            credentials: SorobanCredentials::SourceAccount,
            root_invocation: SorobanAuthorizedInvocation {
                function: SorobanAuthorizedFunction::ContractFn(invocation.clone()),
                sub_invocations: vec![transfer].try_into().map_err(|_| Failure::Encoding)?,
            },
        };
        Ok(Deposit {
            invocation,
            authorization,
        })
    }

    async fn price(&self, deposit: &Deposit, account: &AccountEntry) -> Result<SorobanTransactionData, Failure> {
        let body = Body {
            operations: vec![pool_operation(&self.account.id(), deposit.invocation.clone(), None)?],
            sequence: next_sequence(account)?,
            fee: self.policy.inclusion_fee_stroops,
            last_ledger: None,
            soroban: None,
        };
        let probe = unsigned(build(&self.account.id(), body, now() + LIFETIME_SECONDS)?);
        let encoded = encode_xdr(&probe)?;
        let (simulation, tree) = simulate_with_tree(&self.rpc, &self.pool, &encoded).await?;
        let mut data = accepted_simulation(&simulation, &deposit.authorization)?;
        allow_other_insertions(&mut data)?;
        let next_index = tree.next_index;
        if next_index % CHUNK_LEAVES + LEAVES_IN_FLIGHT >= CHUNK_LEAVES {
            reserve_chunk(&mut data, &self.pool, next_index / CHUNK_LEAVES + 1)?;
        }
        Ok(data)
    }

    async fn submit(
        &self,
        inner: &Hex32,
        deposit: &Deposit,
        account: &AccountEntry,
        data: SorobanTransactionData,
        report: &Report,
    ) -> Result<(Hex32, Finality), Failure> {
        let fee = data
            .resource_fee
            .checked_add(i64::from(self.policy.inclusion_fee_stroops))
            .and_then(|fee| u32::try_from(fee).ok())
            .filter(|fee| *fee <= self.policy.maximum_cost_stroops)
            .ok_or(Failure::CostAboveLimit)?;
        let authorization = Some(deposit.authorization.clone());
        let operation = pool_operation(&self.account.id(), deposit.invocation.clone(), authorization)?;
        let deadline = now() + LIFETIME_SECONDS;
        let body = Body {
            operations: vec![operation],
            sequence: next_sequence(account)?,
            fee,
            last_ledger: None,
            soroban: Some(data),
        };
        let transaction = build(&self.account.id(), body, deadline)?;
        let signed = sign(transaction, self.network, deadline, &[&self.account])?;
        self.journal.start(inner, &signed.hash, deadline)?;
        let started = std::time::Instant::now();
        match send(&self.rpc, &signed).await {
            Ok(Acceptance::Accepted) => {
                self.record(self.journal.submitted(inner));
                report.send_replace(Some(Ok(signed.hash)));
            }
            Ok(Acceptance::Unknown) => {}
            Ok(Acceptance::Refused(reason)) => {
                self.journal.forget(inner)?;
                return Err(Failure::Refused(reason));
            }
            Err(error) => {
                self.journal.forget(inner)?;
                return Err(error.into());
            }
        }
        let finality = follow(&self.rpc, &signed.hash, deadline).await;
        let elapsed = started.elapsed().as_millis();
        services::log!(SERVICE, "deposit {finality:?} fee_limit {fee} final_ms {elapsed}");
        Ok((signed.hash, finality))
    }

    async fn read_account(&self) -> Result<Option<AccountEntry>, RpcError> {
        let found = read_accounts(&self.rpc, &[self.account.id()]).await;
        let found = found.map(|accounts| accounts.into_iter().flatten().next());
        let balance = found.as_ref().map_or(UNKNOWN_BALANCE, balance_of);
        self.state.balance.store(balance, Ordering::Relaxed);
        found
    }

    async fn balance(&self) -> Result<u64, RpcError> {
        Ok(balance_of(&self.read_account().await?))
    }

    async fn require_funds(&self) -> Result<(), Failure> {
        let needed = self.policy.needed(1);
        if self.balance().await? >= needed || self.top_up(needed).await? {
            return Ok(());
        }
        Err(Failure::Empty)
    }

    async fn top_up(&self, needed: u64) -> Result<bool, RpcError> {
        let is_funded = self.friendbot.fund(&self.account.address()).await;
        services::log!(
            SERVICE,
            "friendbot {}",
            if is_funded { "sent test XLM" } else { "refused" }
        );
        if !is_funded {
            return Ok(false);
        }
        for _ in 0..FUNDING_ATTEMPTS {
            if self.balance().await? >= needed {
                return Ok(true);
            }
            tokio::time::sleep(FUNDING_PAUSE).await;
        }
        Ok(false)
    }

    pub async fn prepare(&self) -> Result<(), Failure> {
        match self.require_funds().await {
            Err(Failure::Empty) => {
                services::log!(SERVICE, "{}, waiting for friendbot", Failure::Empty);
                Ok(())
            }
            prepared => prepared,
        }
    }

    pub fn resume(self: &Arc<Self>) -> Result<usize, JournalError> {
        let unfinished = self.journal.unfinished()?;
        let count = unfinished.len();
        let Ok(mut waiting) = self.state.waiting.lock() else {
            return Err(JournalError::Locked);
        };
        for deposit in unfinished {
            let (sender, report) = watch::channel(None);
            waiting.insert(deposit.inner, report);
            let faucet = Arc::clone(self);
            tokio::spawn(async move {
                let _turn = faucet.state.turn.lock().await;
                let finality = follow(&faucet.rpc, &deposit.transaction, deposit.deadline).await;
                services::log!(SERVICE, "resumed deposit {finality:?}");
                let (saved, outcome) = if finality == Finality::Succeeded {
                    (faucet.journal.landed(&deposit.inner), Ok(deposit.transaction))
                } else {
                    (faucet.journal.forget(&deposit.inner), Err(ErrorCode::Unavailable))
                };
                faucet.record(saved);
                if let Ok(mut waiting) = faucet.state.waiting.lock() {
                    waiting.remove(&deposit.inner);
                }
                sender.send_replace(Some(outcome));
            });
        }
        Ok(count)
    }

    pub async fn keep_funded(self: Arc<Self>) {
        loop {
            let is_known = self.state.balance.load(Ordering::Relaxed) != UNKNOWN_BALANCE;
            tokio::time::sleep(if is_known { BALANCE_PERIOD } else { BALANCE_RETRY }).await;
            let low = self.policy.low_balance_stroops;
            if let Ok(balance) = self.balance().await
                && balance < low
                && let Err(error) = self.top_up(low).await
            {
                services::log!(SERVICE, "funding failed: {error}");
            }
        }
    }

    pub async fn finish(&self) {
        self.state.is_stopping.store(true, Ordering::Relaxed);
        let _turn = self.state.turn.lock().await;
    }
}

fn balance_of(account: &Option<AccountEntry>) -> u64 {
    let balance = account.as_ref().map(|account| account.balance);
    balance.and_then(|balance| u64::try_from(balance).ok()).unwrap_or(0)
}

fn next_sequence(account: &AccountEntry) -> Result<i64, Failure> {
    account.seq_num.0.checked_add(1).ok_or(Failure::Encoding)
}
