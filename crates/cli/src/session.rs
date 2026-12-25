use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use api::ErrorCode;
use api::encoding::Hex32;
use api::pool::SpendCall;
use api::relayer::{QUOTE_PATH, QuoteRequest, QuoteResponse, SUBMIT_PATH, SubmitResponse};
use client::context::StellarAddress;
use client::keys::{Keys, SpendKey};
use client::request::{RequestError, Terms, UnprovenSpend};
use client::wallet::Wallet;
use ed25519_dalek::SigningKey;
use zeroize::Zeroizing;

use crate::chain::{Chain, encode_call, encode_deposit};
use crate::files::Home;
use crate::http::{Http, Refused};
use crate::rpc::{Approval, CallFailed, Receipt};
use crate::vault::Vault;
use client_prover::{SpendProver, approval};

const OWN_EXPIRY_LEDGERS: u32 = 60;
const MAXIMUM_EXPIRY_LEDGERS: u32 = 720;
const MINIMUM_EXPIRY_LEDGERS: u32 = 6;
const ATTEMPTS: usize = 3;
const DUPLICATE_COMMITMENT: u32 = 13;
const MAXIMUM_MERGES: usize = 64;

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
    pub proving: Duration,
    pub proof_bytes: usize,
    pub fee: u64,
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

fn failed_on_chain(error: &anyhow::Error) -> bool {
    matches!(error.downcast_ref(), Some(CallFailed::OnChain { .. }))
}

fn never_landed(error: &anyhow::Error) -> bool {
    error.is::<CallFailed>() || error.is::<Refused>()
}

impl<'a> Session<'a> {
    pub fn open(home: &'a Home, chain: Chain<'a>, vault: Vault) -> Result<Self> {
        let context = chain.deployment.context()?;
        let keys = Keys::derive(&vault.seed, &context);
        let mut wallet = Wallet::new(context, keys.viewing);
        chain.load(home, &mut wallet)?;
        wallet.restore_pending(vault.pending.clone());
        Ok(Self {
            home,
            chain,
            vault,
            wallet,
            spend: keys.spend,
        })
    }

    pub fn sync(&mut self) -> Result<()> {
        self.chain.sync(self.home, &mut self.wallet)?;
        self.save_pending()
    }

    pub fn rescan(&mut self) -> Result<()> {
        let mut wallet = self.wallet.restarted();
        self.chain.sync(self.home, &mut wallet)?;
        self.wallet = wallet;
        self.save_pending()
    }

    fn save_pending(&mut self) -> Result<()> {
        if self.vault.pending != *self.wallet.pending() {
            self.vault.pending = self.wallet.pending().clone();
            self.vault.save(self.home)?;
        }
        Ok(())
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
                    self.sync()?;
                    return Ok(receipt);
                }
            }
        }
        bail!("the deposit kept failing")
    }

    fn terms(&self, route: &Route, request: &QuoteRequest) -> Result<Terms> {
        let ledger = self.wallet.ledger();
        match route {
            Route::Direct(account) => Ok(Terms {
                relayer: account.address,
                fee: 0,
                expiry_ledger: ledger.checked_add(OWN_EXPIRY_LEDGERS).context("ledger")?,
            }),
            Route::Relayed(relayer) => {
                let quote: QuoteResponse = relayer.http.post(QUOTE_PATH, request)?;
                ensure!(
                    quote.fee.0 <= relayer.maximum_fee,
                    "the relayer asks for a fee of {} units, allow it with --max-fee",
                    quote.fee.0
                );
                ensure!(
                    (ledger + MINIMUM_EXPIRY_LEDGERS..=ledger + MAXIMUM_EXPIRY_LEDGERS).contains(&quote.expiry_ledger),
                    "the relayer quoted an unusable expiry"
                );
                Ok(Terms {
                    relayer: StellarAddress::parse(&quote.relayer)?,
                    fee: quote.fee.0,
                    expiry_ledger: quote.expiry_ledger,
                })
            }
        }
    }

    fn deliver(&mut self, route: &Route, call: &SpendCall) -> Result<Receipt> {
        let spend = call.spend();
        let (nullifiers, expiry) = (spend.nullifiers, spend.expiry_ledger);
        let result = match route {
            Route::Direct(account) => {
                self.reserve(&nullifiers, expiry)?;
                self.submit_directly(account, call)
            }
            Route::Relayed(relayer) => {
                self.reserve(&nullifiers, expiry)?;
                relayer
                    .http
                    .post::<_, SubmitResponse>(SUBMIT_PATH, call)
                    .and_then(|response| self.chain.rpc.wait(response.transaction.0))
            }
        };
        if let Err(error) = &result
            && never_landed(error)
        {
            self.wallet.release_notes(&nullifiers);
            self.save_pending()?;
        }
        result
    }

    fn submit_directly(&self, account: &Account, call: &SpendCall) -> Result<Receipt> {
        let (function, arguments) = encode_call(call)?;
        let digest = approval(self.wallet.context(), call)?;
        let public = account.key.verifying_key().to_bytes();
        let pool = &self.chain.deployment.pool;
        for attempt in 1..=ATTEMPTS {
            let simulated = self.chain.rpc.simulate(&public, pool, function, arguments.clone())?;
            match self.chain.rpc.submit(&account.key, simulated, &Approval::Spend(digest)) {
                Err(error) if attempt < ATTEMPTS && failed_on_chain(&error) => {
                    eprintln!("{error}, simulating the same proof again");
                }
                result => return result,
            }
        }
        bail!("the pool changed during every attempt")
    }

    fn reserve(&mut self, nullifiers: &[Hex32], expiry: u32) -> Result<()> {
        self.wallet.reserve_notes(nullifiers, expiry);
        self.save_pending()
    }

    pub fn spend(
        &mut self,
        route: &Route,
        request: &QuoteRequest,
        build: impl Fn(&Wallet, &SpendKey, &Terms) -> Result<UnprovenSpend, RequestError>,
    ) -> Result<Outcome> {
        for attempt in 1..=ATTEMPTS {
            self.sync()?;
            let terms = self.terms(route, request)?;
            let unproven = build(&self.wallet, &self.spend, &terms)?;
            let start = Instant::now();
            let call = unproven.prove(&SpendProver)?;
            let proving = start.elapsed();
            match self.deliver(route, &call) {
                Err(error) if attempt < ATTEMPTS && is_retryable(&error) => {
                    eprintln!("{error}, trying again");
                }
                Err(error) => return Err(error),
                Ok(receipt) => {
                    self.sync()?;
                    return Ok(Outcome {
                        receipt,
                        proving,
                        proof_bytes: call.spend().proof.0.len(),
                        fee: terms.fee,
                    });
                }
            }
        }
        bail!("the spend kept failing")
    }

    pub fn merge(&mut self, route: &Route, funds: (u32, u64)) -> Result<Vec<Outcome>> {
        let mut outcomes = Vec::new();
        for _ in 0..MAXIMUM_MERGES {
            self.sync()?;
            let probe = self.terms(route, &QuoteRequest::Transfer)?;
            if self.wallet.prepare_consolidation(&self.spend, funds, &probe)?.is_none() {
                return Ok(outcomes);
            }
            let outcome = self.spend(route, &QuoteRequest::Transfer, |wallet, spend, terms| {
                wallet
                    .prepare_consolidation(spend, funds, terms)?
                    .ok_or(RequestError::MalformedCall)
            })?;
            outcomes.push(outcome);
        }
        bail!("too many notes to merge in one run")
    }
}
