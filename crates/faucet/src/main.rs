#![forbid(unsafe_code)]

mod friendbot;
mod journal;
mod pay;
mod policy;

use std::error::Error;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use api::ErrorCode;
use api::faucet::{FAUCET_PATH, FaucetRequest, FaucetResponse, FaucetStatus};
use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use services::account::Account;
use services::client::ClientAddress;
use services::deployment::Deployment;
use services::limits::{DAY, MINUTE, RateLimit};
use services::rpc::Rpc;
use services::web::{Refusal, cors, read_json, setting, shutdown_signal, unknown_method, unknown_path};
use spec::note::decode_digest;

use crate::friendbot::Friendbot;
use crate::journal::Journal;
use crate::pay::Faucet;
use crate::policy::Policy;

pub const SERVICE: &str = "faucet";
const DEFAULT_DEPLOYMENT: &str = "deployments/testnet.json";
const DEFAULT_LISTEN: &str = "127.0.0.1:8703";
const DEFAULT_POLICY: &str = "scripts/faucet-policy.json";
const DEFAULT_SECRET: &str = ".services/faucet.secret";
const DEFAULT_FRIENDBOT: &str = "https://friendbot.stellar.org";
const NATIVE_CODE: &str = "XLM";
const NATIVE_DECIMALS: u32 = 7;
const MAXIMUM_REQUEST_BYTES: usize = 1 << 10;

struct Shared {
    client_address: ClientAddress,
    faucet: Arc<Faucet>,
    requests: RateLimit,
}

impl Shared {
    fn admit(&self, peer: SocketAddr, headers: &HeaderMap) -> Result<IpAddr, Refusal> {
        let client = self.client_address.of(peer, headers);
        let is_admitted = self.requests.admit(client);
        is_admitted.then_some(client).ok_or(Refusal(ErrorCode::RateLimited))
    }
}

async fn status(
    State(shared): State<Arc<Shared>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<FaucetStatus>, Refusal> {
    shared.admit(peer, &headers)?;
    Ok(Json(shared.faucet.status()?))
}

async fn give(
    State(shared): State<Arc<Shared>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<FaucetResponse>, Refusal> {
    let client = shared.admit(peer, &headers)?;
    let request: FaucetRequest = read_json(body, MAXIMUM_REQUEST_BYTES).await?;
    if request.asset != shared.faucet.asset {
        return Err(ErrorCode::UnsupportedAsset.into());
    }
    let _ = decode_digest(&request.inner.0).map_err(|_| Refusal(ErrorCode::MalformedRequest))?;
    let transaction = shared.faucet.give(request.inner, client).await?;
    Ok(Json(FaucetResponse { transaction }))
}

fn load_account(path: &Path) -> Result<Account, Box<dyn Error>> {
    if path.try_exists()? {
        return Ok(Account::load(path)?);
    }
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory)?;
    }
    let account = Account::create(path)?;
    services::log!(SERVICE, "created the testnet account {}", account.address());
    Ok(account)
}

async fn run() -> Result<(), Box<dyn Error>> {
    let client_address = ClientAddress::from_environment()?;
    let deployment = Deployment::load(&PathBuf::from(setting("TACITA_DEPLOYMENT", DEFAULT_DEPLOYMENT)))?;
    let policy = Policy::load(&PathBuf::from(setting("TACITA_FAUCET_POLICY", DEFAULT_POLICY)))?;
    let listen: SocketAddr = setting("TACITA_FAUCET_LISTEN", DEFAULT_LISTEN).parse()?;
    let journal = PathBuf::from(setting(
        "TACITA_FAUCET_JOURNAL",
        &format!(".services/deposits-{}.sqlite", deployment.pool),
    ));
    let native = deployment
        .assets
        .iter()
        .find(|asset| asset.issuer.is_none() && asset.code == NATIVE_CODE && asset.decimals == NATIVE_DECIMALS)
        .ok_or("the deployment does not list XLM")?;
    let replacement = std::env::var("TACITA_RPC_URL").ok();
    let urls = deployment.rpc_servers(replacement.as_deref());
    let rpc = Rpc::new(SERVICE, &urls, &deployment.network_passphrase)?;
    rpc.pin().await?;
    let faucet = Arc::new(Faucet {
        account: load_account(&PathBuf::from(setting("TACITA_FAUCET_SECRET_FILE", DEFAULT_SECRET)))?,
        network: deployment.network(),
        pool: deployment.pool.parse().map_err(|_| "pool address is invalid")?,
        token: native.contract.parse().map_err(|_| "asset address is invalid")?,
        asset: native.id,
        rpc,
        friendbot: Friendbot::new(&setting("TACITA_FRIENDBOT_URL", DEFAULT_FRIENDBOT))?,
        journal: Journal::open(&journal)?,
        clients: RateLimit::new(policy.deposits_per_day, DAY),
        policy,
        state: pay::State::default(),
    });
    faucet.prepare().await?;
    let resumed = faucet.resume()?;
    services::log!(SERVICE, "resumed {resumed} unfinished deposits");
    let shared = Arc::new(Shared {
        client_address,
        requests: RateLimit::new(faucet.policy.requests_per_minute, MINUTE),
        faucet: Arc::clone(&faucet),
    });
    let router = Router::new()
        .route(FAUCET_PATH, get(status).post(give))
        .fallback(unknown_path)
        .method_not_allowed_fallback(unknown_method)
        .layer(cors())
        .with_state(shared);
    let listener = tokio::net::TcpListener::bind(listen).await?;
    services::log!(
        SERVICE,
        "{} listening on {}",
        faucet.account.address(),
        listener.local_addr()?
    );
    let shutdown = shutdown_signal()?;
    let funding = tokio::spawn(Arc::clone(&faucet).keep_funded());
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service).with_graceful_shutdown(shutdown).await?;
    faucet.finish().await;
    funding.abort();
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let result = if std::env::args().len() == 1 {
        run().await
    } else {
        Err("usage: faucet".into())
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{SERVICE}: {error}");
            ExitCode::FAILURE
        }
    }
}
