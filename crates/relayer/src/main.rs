#![forbid(unsafe_code)]

mod channels;
mod check;
mod claims;
mod journal;
mod limits;
mod network;
mod policy;
mod secret;
mod submit;
mod transaction;

use core::time::Duration;
use std::error::Error;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use api::ErrorCode;
use api::encoding::Amount;
use api::relayer::{QUOTE_PATH, QuoteRequest, QuoteResponse, SUBMIT_PATH, SubmitRequest, SubmitResponse};
use axum::body::{Body, to_bytes};
use axum::extract::{ConnectInfo, State};
use axum::routing::post;
use axum::{Json, Router};
use serde::de::DeserializeOwned;
use services::deployment::Deployment;
use services::rpc::Rpc;
use services::web::{Refusal, cors, shutdown_signal, unknown_method, unknown_path};
use tokio::sync::Semaphore;
use zeroize::Zeroizing;

use crate::channels::{Channels, Treasury};
use crate::check::{MAXIMUM_PROOF_BYTES, Rules};
use crate::claims::Claims;
use crate::journal::Journal;
use crate::limits::{RateLimit, SponsorBudget};
use crate::policy::{Kind, Policy};
use crate::secret::Account;
use crate::submit::{Relayer, answer};

pub const SERVICE: &str = "relayer";
const DEFAULT_DEPLOYMENT: &str = "deployments/testnet.json";
const DEFAULT_LISTEN: &str = "127.0.0.1:8702";
const DEFAULT_POLICY: &str = "scripts/relayer-policy.json";
const DEFAULT_SECRET: &str = ".services/relayer.secret";
const DEFAULT_JOURNAL: &str = ".services/submissions.sqlite";
const DEFAULT_SPONSOR: &str = ".services/sponsor.json";
const MAXIMUM_QUOTE_BYTES: usize = 1 << 10;
const MAXIMUM_SUBMIT_BYTES: usize = 2 * MAXIMUM_PROOF_BYTES + (16 << 10);
const BODY_TIMEOUT: Duration = Duration::from_secs(10);
const CONCURRENT_REQUESTS: usize = 64;
const LEDGER_PERIOD: Duration = Duration::from_millis(2500);
const LEDGER_FAILURES: u32 = 12;
const FUNDING_PERIOD: Duration = Duration::from_secs(60);

struct Shared {
    relayer: Arc<Relayer>,
    quotes: RateLimit,
    submissions: RateLimit,
    requests: Semaphore,
}

type Answer<T> = Result<Json<T>, Refusal>;

async fn read_json<T: DeserializeOwned>(body: Body, maximum: usize) -> Result<T, Refusal> {
    let bytes = tokio::time::timeout(BODY_TIMEOUT, to_bytes(body, maximum))
        .await
        .map_err(|_| Refusal(ErrorCode::MalformedRequest))?
        .map_err(|_| Refusal(ErrorCode::MalformedRequest))?;
    serde_json::from_slice(&bytes).map_err(|_| Refusal(ErrorCode::MalformedRequest))
}

async fn quote(
    State(shared): State<Arc<Shared>>,
    ConnectInfo(client): ConnectInfo<SocketAddr>,
    body: Body,
) -> Answer<QuoteResponse> {
    if !shared.quotes.admit(client.ip()) {
        return Err(ErrorCode::RateLimited.into());
    }
    let request: QuoteRequest = read_json(body, MAXIMUM_QUOTE_BYTES).await?;
    let rules = &shared.relayer.rules;
    let price = |kind, asset| {
        rules
            .deployment
            .asset(asset)
            .and_then(|asset| rules.policy.fee(kind, asset))
            .ok_or(Refusal(ErrorCode::UnsupportedAsset))
    };
    let fee = match request {
        QuoteRequest::Transfer => 0,
        QuoteRequest::Withdraw { asset } => price(Kind::Withdraw, asset)?,
        QuoteRequest::Swap { asset } => price(Kind::Swap, asset)?,
    };
    let ledger = shared.relayer.ledger().ok_or(Refusal(ErrorCode::Unavailable))?;
    Ok(Json(QuoteResponse {
        relayer: rules.relayer.clone(),
        fee: Amount(fee),
        expiry_ledger: ledger.saturating_add(rules.policy.quote_ledgers),
    }))
}

async fn submit(
    State(shared): State<Arc<Shared>>,
    ConnectInfo(client): ConnectInfo<SocketAddr>,
    body: Body,
) -> Answer<SubmitResponse> {
    if !shared.submissions.admit(client.ip()) {
        return Err(ErrorCode::RateLimited.into());
    }
    let _permit = shared
        .requests
        .try_acquire()
        .map_err(|_| Refusal(ErrorCode::RateLimited))?;
    let call: SubmitRequest = read_json(body, MAXIMUM_SUBMIT_BYTES).await?;
    let transaction = answer(shared.relayer.accept(call)?).await?;
    Ok(Json(SubmitResponse { transaction }))
}

async fn follow_ledger(relayer: Arc<Relayer>) {
    let mut failures = 0u32;
    loop {
        tokio::time::sleep(LEDGER_PERIOD).await;
        match relayer.rpc.health().await {
            Ok(health) => {
                failures = 0;
                relayer.ledger.fetch_max(health.latest_ledger, Ordering::Relaxed);
            }
            Err(error) => {
                failures = failures.saturating_add(1);
                if failures == LEDGER_FAILURES {
                    services::log!(SERVICE, "paused: {error}");
                    relayer.ledger.store(0, Ordering::Relaxed);
                }
            }
        }
    }
}

fn treasury(relayer: &Relayer) -> Treasury<'_> {
    let issued = relayer
        .rules
        .deployment
        .assets
        .iter()
        .filter_map(|asset| Some((asset.code.clone(), asset.issuer.clone()?)))
        .collect();
    Treasury {
        rpc: &relayer.rpc,
        network: relayer.rules.context.network,
        relayer: &relayer.account,
        policy: &relayer.rules.policy,
        issued,
    }
}

async fn keep_funded(relayer: Arc<Relayer>) {
    loop {
        tokio::time::sleep(FUNDING_PERIOD).await;
        match treasury(&relayer).maintain().await {
            Ok(0) => {}
            Ok(count) => services::log!(SERVICE, "funded accounts with {count} operations"),
            Err(error) => services::log!(SERVICE, "funding failed: {error}"),
        }
    }
}

fn setting(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn load_account() -> Result<Account, Box<dyn Error>> {
    if let Ok(text) = std::env::var("PQSWAP_RELAYER_SECRET") {
        return Ok(Account::parse(&Zeroizing::new(text))?);
    }
    let path = PathBuf::from(setting("PQSWAP_RELAYER_SECRET_FILE", DEFAULT_SECRET));
    Ok(Account::load(&path)?)
}

fn public_address(account: &Account) -> String {
    services::xdr::ScAddress::Account(account.id()).to_string()
}

async fn run() -> Result<(), Box<dyn Error>> {
    let account = load_account()?;
    let deployment = Deployment::load(&PathBuf::from(setting("PQSWAP_DEPLOYMENT", DEFAULT_DEPLOYMENT)))?;
    let policy = Policy::load(&PathBuf::from(setting("PQSWAP_RELAYER_POLICY", DEFAULT_POLICY)))?;
    let listen: SocketAddr = setting("PQSWAP_RELAYER_LISTEN", DEFAULT_LISTEN).parse()?;
    let sponsor = PathBuf::from(setting("PQSWAP_RELAYER_SPONSOR_FILE", DEFAULT_SPONSOR));
    let journal = PathBuf::from(setting("PQSWAP_RELAYER_JOURNAL", DEFAULT_JOURNAL));
    let replacement = std::env::var("PQSWAP_RPC_URL").ok();
    let urls = deployment.rpc_servers(replacement.as_deref());
    let rpc = Rpc::new(SERVICE, &urls, &deployment.network_passphrase)?;
    rpc.pin().await?;
    let channels = policy.channels;
    let relayer = Arc::new(Relayer {
        pool: deployment.pool.parse().map_err(|_| "pool address is invalid")?,
        channels: Channels::new(&account, channels),
        claims: Claims::default(),
        journal: Journal::open(&journal)?,
        sponsor: SponsorBudget::open(&sponsor, policy.sponsored_stroops_per_day)?,
        ledger: AtomicU32::new(rpc.health().await?.latest_ledger),
        rules: Rules {
            context: deployment.context()?,
            relayer: public_address(&account),
            deployment,
            policy,
        },
        rpc,
        account,
    });
    let operations = treasury(&relayer).maintain().await?;
    services::log!(SERVICE, "accounts ready after {operations} operations");
    let resumed = relayer.resume()?;
    services::log!(SERVICE, "resumed {resumed} unfinished calls");
    let policy = &relayer.rules.policy;
    let shared = Arc::new(Shared {
        quotes: RateLimit::new(policy.quotes_per_minute),
        submissions: RateLimit::new(policy.submissions_per_minute),
        requests: Semaphore::new(CONCURRENT_REQUESTS),
        relayer: Arc::clone(&relayer),
    });
    let router = Router::new()
        .route(QUOTE_PATH, post(quote))
        .route(SUBMIT_PATH, post(submit))
        .fallback(unknown_path)
        .method_not_allowed_fallback(unknown_method)
        .layer(cors())
        .with_state(shared);
    let listener = tokio::net::TcpListener::bind(listen).await?;
    services::log!(
        SERVICE,
        "{} listening on {}",
        relayer.rules.relayer,
        listener.local_addr()?
    );
    let shutdown = shutdown_signal()?;
    let clock = tokio::spawn(follow_ledger(Arc::clone(&relayer)));
    let funding = tokio::spawn(keep_funded(Arc::clone(&relayer)));
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service).with_graceful_shutdown(shutdown).await?;
    relayer.channels.drain(channels).await;
    clock.abort();
    funding.abort();
    Ok(())
}

fn create_secret(path: &str) -> Result<(), Box<dyn Error>> {
    let account = Account::create(&PathBuf::from(path))?;
    println!("{}", public_address(&account));
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let result = match arguments.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => run().await,
        ["create-secret", path] => create_secret(path),
        _ => Err("usage: relayer | relayer create-secret <path>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{SERVICE}: {error}");
            ExitCode::FAILURE
        }
    }
}
