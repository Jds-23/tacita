use std::collections::BTreeMap;
use std::fmt;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use api::ErrorCode;
use api::encoding::{Hex32, encode_hex};
use api::pool::SpendCall;
use api::relayer::{QUOTE_PATH, QuoteRequest, QuoteResponse, SUBMIT_PATH, SubmitResponse};
use client::context::StellarAddress;
use client::history::printable;
use client::keys::{Keys, SpendKey};
use client::note::commit;
use client::pending::{Intent, Landing, MAXIMUM_EXPIRY_LEDGERS, PendingSpend, SpendStatus, minutes_until};
use client::request::{RequestError, Terms, UnprovenSpend};
use client::wallet::Wallet;
use ed25519_dalek::SigningKey;
use spec::note::{decode_digest, encode_digest};
use zeroize::Zeroizing;

use crate::chain::{Chain, encode_call, encode_deposit};
use crate::files::Home;
use crate::http::{Http, Refused};
use crate::rpc::{Approval, CallFailed, Receipt};
use crate::vault::Vault;
use client_prover::{SpendProver, approval};

const OWN_EXPIRY_LEDGERS: u32 = 60;
const MINIMUM_EXPIRY_LEDGERS: u32 = 6;
const ATTEMPTS: usize = 3;
const DUPLICATE_COMMITMENT: u32 = 13;
const MAXIMUM_MERGES: usize = 64;
const CONFIRMATION_LEDGERS: u32 = 24;
const CONFIRMATION_POLLS: usize = 90;
const CONFIRMATION_PAUSE: Duration = Duration::from_secs(2);

pub struct Account {
    key: SigningKey,
    pub address: StellarAddress,
}

impl Account {
    pub fn parse(text: &Zeroizing<String>) -> Result<Self> {
        let private = stellar_strkey::ed25519::PrivateKey::from_string(text)
            .map_err(|_| anyhow!("the account key file does not hold an S... secret key"))?;
        let bytes = Zeroizing::new(private.0);
        let key = SigningKey::from_bytes(&bytes);
        let public = stellar_strkey::ed25519::PublicKey(key.verifying_key().to_bytes());
        Ok(Self {
            address: StellarAddress::parse(public.to_string().as_str())?,
            key,
        })
    }
}

pub struct Relayer {
    http: Http,
    maximum_fee: u64,
}

impl Relayer {
    pub fn new(url: &str, maximum_fee: u64) -> Result<Self> {
        Ok(Self {
            http: Http::new(url)?,
            maximum_fee,
        })
    }
}

pub enum Route {
    Direct(Account),
    Relayed(Relayer),
}

pub struct Outcome {
    pub receipt: Receipt,
    pub landing: Landing,
    pub proving: Duration,
    pub proof_bytes: usize,
    pub fee: u64,
}

#[derive(Debug)]
pub struct Unconfirmed {
    id: Hex32,
    answer: String,
    expiry_ledger: u32,
    ledger: u32,
}

impl fmt::Display for Unconfirmed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let id = encode_hex(&self.id.0);
        write!(
            formatter,
            "submitted, not confirmed: {}\n\
             The payment may still be executed until ledger {}, about {} minutes from now. Its notes stay reserved until then.\n\
             Do not pay again in another way before that. Run sync to see what happened.\n\
             To try again now, repeat the command with --retry {id}. At most one of the attempts can be executed.",
            self.answer,
            self.expiry_ledger,
            minutes_until(self.expiry_ledger, self.ledger)
        )
    }
}

impl std::error::Error for Unconfirmed {}

struct Attempt {
    reserved: PendingSpend,
    sent: Instant,
    proving: Duration,
    proof_bytes: usize,
    fee: u64,
}

struct Delivery {
    was_sent: bool,
    result: Result<String>,
    receipt: Option<Receipt>,
}

impl Delivery {
    fn failed(was_sent: bool, error: anyhow::Error) -> Self {
        Self {
            was_sent,
            result: Err(error),
            receipt: None,
        }
    }

    fn is_refused(&self) -> bool {
        let Err(error) = &self.result else {
            return false;
        };
        match error.downcast_ref::<Refused>() {
            Some(Refused(code)) => *code != ErrorCode::NullifierPending,
            None => !self.was_sent || error.is::<CallFailed>(),
        }
    }

    fn is_retryable(&self) -> bool {
        self.result.as_ref().is_err_and(is_retryable)
    }

    fn answer(&self) -> String {
        match &self.result {
            Ok(answer) => answer.clone(),
            Err(error) => describe(error),
        }
    }
}

pub struct Session<'a> {
    pub home: &'a Home,
    pub chain: Chain<'a>,
    pub vault: Vault,
    pub wallet: Wallet,
    pub spend: SpendKey,
}

fn is_retryable(error: &anyhow::Error) -> bool {
    match (error.downcast_ref::<CallFailed>(), error.downcast_ref::<Refused>()) {
        (Some(CallFailed::Simulation { codes, .. }), _) => codes.contains(&DUPLICATE_COMMITMENT),
        (Some(CallFailed::OnChain { .. }), _) => false,
        (None, Some(Refused(code))) => *code == ErrorCode::DuplicateCommitment,
        (None, None) => false,
    }
}

fn describe(error: &anyhow::Error) -> String {
    printable(&format!("{error:#}"))
}

fn failed_on_chain(error: &anyhow::Error) -> bool {
    matches!(error.downcast_ref(), Some(CallFailed::OnChain { .. }))
}

impl<'a> Session<'a> {
    pub fn open(home: &'a Home, chain: Chain<'a>, vault: Vault) -> Result<Self> {
        let context = chain.deployment.context()?;
        let keys = Keys::derive(&vault.seed, &context);
        let mut wallet = Wallet::new(context, keys.viewing);
        wallet.restore_pending(vault.pending.clone());
        chain.load(home, &mut wallet)?;
        if vault.is_restored {
            wallet.mark_restored();
        }
        Ok(Self {
            home,
            chain,
            vault,
            wallet,
            spend: keys.spend,
        })
    }

    pub fn sync(&mut self) -> Result<()> {
        let earlier = self.wallet.pending().spends.clone();
        self.refresh()?;
        self.report(&earlier);
        Ok(())
    }

    pub fn rescan(&mut self) -> Result<()> {
        let earlier = self.wallet.pending().spends.clone();
        let mut wallet = self.wallet.restarted();
        self.chain.sync(self.home, &mut wallet)?;
        self.wallet = wallet;
        self.save_pending()?;
        self.report(&earlier);
        Ok(())
    }

    fn refresh(&mut self) -> Result<()> {
        self.chain.sync(self.home, &mut self.wallet)?;
        self.save_pending()
    }

    fn report(&self, earlier: &[PendingSpend]) {
        let mut payments: BTreeMap<Hex32, Vec<PendingSpend>> = BTreeMap::new();
        for spend in earlier {
            payments.entry(spend.id).or_default().push(*spend);
        }
        for (id, attempts) in payments {
            let id = encode_hex(&id.0);
            match self.wallet.settlement(&attempts) {
                Some(SpendStatus::Confirmed(landing)) => eprintln!(
                    "The earlier payment {id} was executed in transaction {}.",
                    encode_hex(&landing.transaction.0)
                ),
                Some(SpendStatus::Contradicted(_)) => eprintln!(
                    "The pool holds the outputs of payment {id}, but the event source reports other nullifiers. Run rescan without an indexer."
                ),
                Some(SpendStatus::Unresolved { expiry_ledger }) => eprintln!(
                    "The earlier payment {id} may still be executed until ledger {expiry_ledger}, about {} minutes from now.",
                    minutes_until(expiry_ledger, self.wallet.ledger())
                ),
                Some(SpendStatus::Expired) => {
                    eprintln!("The earlier payment {id} was not executed and no longer can be.");
                }
                Some(SpendStatus::Replaced) => {
                    eprintln!("The notes of the earlier payment {id} were spent by another call. See history.");
                }
                None => {}
            }
        }
    }

    fn save_pending(&mut self) -> Result<()> {
        if self.vault.pending != *self.wallet.pending() {
            self.vault.pending = self.wallet.pending().clone();
            self.vault.save(self.home)?;
        }
        Ok(())
    }

    fn wait_for<T>(&mut self, mut found: impl FnMut(&Wallet) -> Option<T>) -> Result<Option<T>> {
        let mut last_ledger = None;
        for _ in 0..CONFIRMATION_POLLS {
            match self.refresh() {
                Err(error) => eprintln!("{}", printable(&format!("{error}, trying again"))),
                Ok(()) => {
                    if let Some(value) = found(&self.wallet) {
                        return Ok(Some(value));
                    }
                    let ledger = self.wallet.ledger();
                    if ledger > *last_ledger.get_or_insert(ledger.saturating_add(CONFIRMATION_LEDGERS)) {
                        return Ok(None);
                    }
                }
            }
            sleep(CONFIRMATION_PAUSE);
        }
        Ok(None)
    }

    pub fn deposit(&mut self, account: &Account, asset: u32, amount: u64) -> Result<Receipt> {
        let pool = &self.chain.deployment.pool.clone();
        let token = &self.chain.deployment.contract(asset)?.to_owned();
        for attempt in 1..=ATTEMPTS {
            self.sync()?;
            let prepared = self.wallet.prepare_deposit(asset, amount)?;
            let arguments = encode_deposit(&account.address.to_string(), &prepared.call)?;
            let public = account.key.verifying_key().to_bytes();
            let result = self
                .chain
                .rpc
                .simulate(&public, pool, "deposit", arguments)
                .and_then(|simulated| {
                    let expiry = self.wallet.ledger().saturating_add(OWN_EXPIRY_LEDGERS);
                    self.wallet.reserve_deposit(prepared.counter, expiry);
                    self.save_pending()?;
                    let approval = Approval::Deposit { token, amount };
                    self.chain.rpc.submit(&account.key, simulated, &approval)
                });
            match result {
                Err(error) if attempt < ATTEMPTS && (is_retryable(&error) || failed_on_chain(&error)) => {
                    eprintln!("{error}, trying again with another blinding");
                }
                Err(error) => return Err(error),
                Ok(receipt) => {
                    let inner = decode_digest(&prepared.call.inner.0).map_err(|_| RequestError::MalformedCall)?;
                    let commitment = commit(&inner, amount, asset).ok_or(RequestError::InvalidAsset)?;
                    let expected = encode_digest(&commitment);
                    let is_held = |wallet: &Wallet| {
                        let mut notes = wallet.notes().iter();
                        notes.any(|note| note.commitment == expected).then_some(())
                    };
                    self.wait_for(is_held)?.with_context(|| {
                        format!(
                            "submitted, not confirmed: the pool has no event yet for transaction {}, sync later",
                            encode_hex(&receipt.hash)
                        )
                    })?;
                    return Ok(receipt);
                }
            }
        }
        bail!("the deposit kept failing")
    }

    fn terms(&self, route: &Route, request: &QuoteRequest, intent: Intent) -> Result<Terms> {
        let ledger = self.wallet.ledger();
        match route {
            Route::Direct(account) => Ok(Terms {
                relayer: account.address,
                fee: 0,
                expiry_ledger: ledger.checked_add(OWN_EXPIRY_LEDGERS).context("ledger")?,
                intent,
            }),
            Route::Relayed(relayer) => {
                let quote: QuoteResponse = relayer.http.post(QUOTE_PATH, request)?;
                ensure!(
                    quote.fee.0 <= relayer.maximum_fee,
                    "the relayer asks for a fee of {} units, allow it with --max-fee",
                    quote.fee.0
                );
                let usable =
                    ledger.saturating_add(MINIMUM_EXPIRY_LEDGERS)..=ledger.saturating_add(MAXIMUM_EXPIRY_LEDGERS);
                ensure!(
                    usable.contains(&quote.expiry_ledger),
                    "the relayer quoted an unusable expiry"
                );
                Ok(Terms {
                    relayer: StellarAddress::parse(&quote.relayer)?,
                    fee: quote.fee.0,
                    expiry_ledger: quote.expiry_ledger,
                    intent,
                })
            }
        }
    }

    fn deliver(&mut self, route: &Route, call: &SpendCall, reserved: &PendingSpend) -> Result<Delivery> {
        match route {
            Route::Direct(account) => match self.submit_directly(account, call) {
                Ok(receipt) => Ok(Delivery {
                    was_sent: true,
                    result: Ok(format!("transaction {}", encode_hex(&receipt.hash))),
                    receipt: Some(receipt),
                }),
                Err((was_sent, error)) => {
                    if !was_sent {
                        self.wallet.discard_unsent(reserved);
                        self.save_pending()?;
                    }
                    Ok(Delivery::failed(was_sent, error))
                }
            },
            Route::Relayed(relayer) => Ok(match relayer.http.post::<_, SubmitResponse>(SUBMIT_PATH, call) {
                Ok(response) => Delivery {
                    was_sent: true,
                    result: Ok(format!(
                        "the relayer named transaction {}",
                        encode_hex(&response.transaction.0)
                    )),
                    receipt: None,
                },
                Err(error) => Delivery::failed(true, error),
            }),
        }
    }

    fn submit_directly(&self, account: &Account, call: &SpendCall) -> Result<Receipt, (bool, anyhow::Error)> {
        let unsent = |error: anyhow::Error| (false, error);
        let (function, arguments) = encode_call(call).map_err(unsent)?;
        let digest = approval(self.wallet.context(), call).map_err(|error| unsent(error.into()))?;
        let public = account.key.verifying_key().to_bytes();
        let pool = &self.chain.deployment.pool;
        for attempt in 1..=ATTEMPTS {
            let was_sent = attempt > 1;
            let simulated = self
                .chain
                .rpc
                .simulate(&public, pool, function, arguments.clone())
                .map_err(|error| (was_sent, error))?;
            match self.chain.rpc.submit(&account.key, simulated, &Approval::Spend(digest)) {
                Err(error) if attempt < ATTEMPTS && failed_on_chain(&error) => {
                    eprintln!("{error}, simulating the same proof again");
                }
                Err(error) => return Err((true, error)),
                Ok(receipt) => return Ok(receipt),
            }
        }
        Err((true, anyhow!("the pool changed during every attempt")))
    }

    fn attempt(
        &mut self,
        route: &Route,
        request: &QuoteRequest,
        intent: Intent,
        build: impl Fn(&Wallet, &SpendKey, &Terms) -> Result<UnprovenSpend, RequestError>,
    ) -> Result<(Attempt, SpendCall)> {
        let terms = self.terms(route, request, intent)?;
        let unproven = build(&self.wallet, &self.spend, &terms)?;
        let start = Instant::now();
        let call = unproven.prove(&SpendProver)?;
        let proving = start.elapsed();
        let reserved = self.wallet.reserve_spend(&call)?;
        self.save_pending()?;
        let attempt = Attempt {
            reserved,
            sent: Instant::now(),
            proving,
            proof_bytes: call.spend().proof.0.len(),
            fee: terms.fee,
        };
        Ok((attempt, call))
    }

    fn follow(&mut self, sent: &[PendingSpend], is_refused: bool) -> Result<Option<SpendStatus>> {
        if is_refused {
            if let Err(error) = self.refresh() {
                eprintln!("{}", describe(&error));
            }
        } else {
            self.wait_for(|wallet| {
                wallet
                    .settlement(sent)
                    .filter(|status| !matches!(status, SpendStatus::Unresolved { .. }))
            })?;
        }
        Ok(self.wallet.settlement(sent))
    }

    pub fn spend(
        &mut self,
        route: &Route,
        request: &QuoteRequest,
        intent: Intent,
        build: impl Fn(&Wallet, &SpendKey, &Terms) -> Result<UnprovenSpend, RequestError>,
    ) -> Result<Outcome> {
        let mut current = intent;
        let mut attempts: Vec<Attempt> = Vec::new();
        let mut sent: Vec<PendingSpend> = Vec::new();
        self.sync()?;
        for count in 1..=ATTEMPTS {
            let (attempt, call) = match self.attempt(route, request, current, &build) {
                Ok(prepared) => prepared,
                Err(error) if sent.is_empty() => return Err(error),
                Err(error) => {
                    let status = self.follow(&sent, true)?;
                    return self.conclude(attempts, status, describe(&error), None);
                }
            };
            let delivery = self.deliver(route, &call, &attempt.reserved)?;
            if delivery.was_sent {
                sent.push(attempt.reserved);
                attempts.push(attempt);
            }
            let status = self.follow(&sent, delivery.is_refused())?;
            let next = match (status, sent.last()) {
                (Some(status), Some(last)) => status.next_intent(last.id, intent),
                _ => Some(current),
            };
            if let Some(next) = next
                && delivery.is_retryable()
                && count < ATTEMPTS
            {
                eprintln!("{}, trying again", delivery.answer());
                current = next;
                continue;
            }
            let answer = delivery.answer();
            return match delivery.result {
                Err(error) if sent.is_empty() => Err(error),
                _ => self.conclude(attempts, status, answer, delivery.receipt),
            };
        }
        bail!("the spend kept failing")
    }

    fn conclude(
        &self,
        attempts: Vec<Attempt>,
        status: Option<SpendStatus>,
        answer: String,
        receipt: Option<Receipt>,
    ) -> Result<Outcome> {
        let last = attempts.last().context("nothing was sent")?.reserved.id;
        match status.context("nothing was sent")? {
            SpendStatus::Confirmed(landing) => {
                let landed = attempts
                    .into_iter()
                    .find(|attempt| attempt.reserved.commitments == landing.commitments)
                    .context("the landed attempt is unknown")?;
                let receipt = receipt.filter(|receipt| receipt.hash == landing.transaction.0);
                Ok(Outcome {
                    receipt: receipt.unwrap_or(Receipt {
                        hash: landing.transaction.0,
                        ledger: landing.ledger,
                        fee_stroops: None,
                        instructions: None,
                        bytes: None,
                        wait: landed.sent.elapsed(),
                    }),
                    landing,
                    proving: landed.proving,
                    proof_bytes: landed.proof_bytes,
                    fee: landed.fee,
                })
            }
            SpendStatus::Contradicted(_) => bail!(
                "not confirmed: the pool holds the outputs of this payment, but the event source reports other nullifiers. Do not pay again, run rescan without an indexer"
            ),
            SpendStatus::Expired => bail!("the payment was not executed and no longer can be: {answer}"),
            SpendStatus::Replaced => bail!(
                "this attempt was not executed, because another call spent its notes, probably an earlier attempt of the payment. Do not pay again before you looked at the history"
            ),
            SpendStatus::Unresolved { expiry_ledger } => Err(Unconfirmed {
                id: last,
                answer,
                expiry_ledger,
                ledger: self.wallet.ledger(),
            }
            .into()),
        }
    }

    pub fn merge(&mut self, route: &Route, funds: (u32, u64), intent: Intent) -> Result<(Vec<Outcome>, Intent)> {
        let mut outcomes = Vec::new();
        let mut current = intent;
        for _ in 0..MAXIMUM_MERGES {
            self.sync()?;
            let probe = self.terms(route, &QuoteRequest::Transfer, current)?;
            if self.wallet.prepare_consolidation(&self.spend, funds, &probe)?.is_none() {
                return Ok((outcomes, current));
            }
            let outcome = self.spend(route, &QuoteRequest::Transfer, current, |wallet, spend, terms| {
                wallet
                    .prepare_consolidation(spend, funds, terms)?
                    .ok_or(RequestError::MalformedCall)
            })?;
            outcomes.push(outcome);
            if matches!(current, Intent::Retry { .. }) {
                current = Intent::Separate;
            }
        }
        bail!("too many notes to merge in one run")
    }
}
