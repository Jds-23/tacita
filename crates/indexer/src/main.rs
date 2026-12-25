#![forbid(unsafe_code)]

mod store;
mod sync;

use core::time::Duration;
use std::error::Error;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, RwLock};

use api::ErrorCode;
use api::encoding::Hex32;
use api::indexer::{
    EVENTS_PATH, EventsResponse, LEAVES_PATH, LeavesResponse, MAXIMUM_EVENTS, MAXIMUM_LEAVES, RangeQuery, STATUS_PATH,
    StatusResponse,
};
use api::pool::PoolEvent;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use services::chain::TreeState;
use services::deployment::Deployment;
use services::rpc::Rpc;
use services::web::{Refusal, cors, shutdown_signal, unknown_method, unknown_path};
use tokio::sync::Semaphore;

use crate::store::Store;
use crate::sync::{Indexer, Progress, Source, SyncError};

const SERVICE: &str = "indexer";
const DEFAULT_DEPLOYMENT: &str = "deployments/testnet.json";
const DEFAULT_LISTEN: &str = "127.0.0.1:8701";
const DEFAULT_DATABASE: &str = ".services/indexer.sqlite";
const DEFAULT_POLL_MILLISECONDS: u64 = 2500;
const CONCURRENT_READS: usize = 32;

struct Verified {
    state: TreeState,
    leaves: Vec<Hex32>,
}

struct Shared {
    network: Hex32,
    pool: String,
    verified: RwLock<Option<Verified>>,
    reader: Mutex<Store>,
    reads: Semaphore,
}

type Answer<T> = Result<Json<T>, Refusal>;

const UNAVAILABLE: Refusal = Refusal(ErrorCode::Unavailable);

impl Shared {
    fn read<T>(&self, view: impl FnOnce(&Verified) -> Result<T, Refusal>) -> Result<T, Refusal> {
        let guard = self.verified.read().map_err(|_| UNAVAILABLE)?;
        view(guard.as_ref().ok_or(UNAVAILABLE)?)
    }

    fn withdraw(&self) {
        if let Ok(mut verified) = self.verified.write() {
            *verified = None;
        }
    }

    fn publish(&self, indexer: &Indexer, state: TreeState) {
        let Ok(mut verified) = self.verified.write() else {
            return;
        };
        let mut leaves = verified.take().map_or(Vec::new(), |known| known.leaves);
        let tree = indexer.tree();
        leaves.extend(
            (leaves.len()..tree.len())
                .map_while(|position| tree.leaf(position))
                .map(|leaf| Hex32(spec::note::encode_digest(leaf))),
        );
        *verified = Some(Verified { state, leaves });
    }

    fn matches_leaves(&self, events: &[PoolEvent]) -> Result<bool, Refusal> {
        self.read(|verified| {
            Ok(events.iter().all(|event| {
                let commitments = event.body.commitments();
                let start = event.first_leaf as usize;
                verified.leaves.get(start..start + commitments.len()) == Some(commitments)
            }))
        })
    }
}

fn require_range(range: Result<Query<RangeQuery>, QueryRejection>, maximum: u32) -> Result<RangeQuery, Refusal> {
    let Query(range) = range.map_err(|_| Refusal(ErrorCode::MalformedRequest))?;
    if range.limit == 0 || range.limit > maximum {
        return Err(ErrorCode::OutOfRange.into());
    }
    Ok(range)
}

fn require_known(from: u32, verified: &Verified) -> Result<(), Refusal> {
    if from > verified.state.next_index {
        return Err(ErrorCode::OutOfRange.into());
    }
    Ok(())
}

async fn status(State(shared): State<Arc<Shared>>) -> Answer<StatusResponse> {
    shared.read(|verified| {
        Ok(Json(StatusResponse {
            network: shared.network,
            pool: shared.pool.clone(),
            ledger: verified.state.ledger,
            next_index: verified.state.next_index,
            root: Hex32(verified.state.root),
        }))
    })
}

async fn leaves(
    State(shared): State<Arc<Shared>>,
    range: Result<Query<RangeQuery>, QueryRejection>,
) -> Answer<LeavesResponse> {
    let RangeQuery { from, limit } = require_range(range, MAXIMUM_LEAVES)?;
    shared.read(|verified| {
        require_known(from, verified)?;
        let leaves = verified
            .leaves
            .iter()
            .skip(from as usize)
            .take(limit as usize)
            .copied()
            .collect();
        Ok(Json(LeavesResponse { from, leaves }))
    })
}

async fn events(
    State(shared): State<Arc<Shared>>,
    range: Result<Query<RangeQuery>, QueryRejection>,
) -> Answer<EventsResponse> {
    let RangeQuery { from, limit } = require_range(range, MAXIMUM_EVENTS)?;
    let next_index = shared.read(|verified| require_known(from, verified).map(|()| verified.state.next_index))?;
    let _permit = shared.reads.acquire().await.map_err(|_| UNAVAILABLE)?;
    let reader = Arc::clone(&shared);
    let events = tokio::task::spawn_blocking(move || {
        let store = reader.reader.lock().map_err(|_| UNAVAILABLE)?;
        store.events(from, next_index, limit).map_err(|_| UNAVAILABLE)
    })
    .await
    .map_err(|_| UNAVAILABLE)??;
    if !shared.matches_leaves(&events)? {
        services::log!(SERVICE, "stored events do not match the tree");
        shared.withdraw();
        return Err(UNAVAILABLE);
    }
    Ok(Json(EventsResponse { next_index, events }))
}

fn report(progress: &Progress) {
    if progress.events > 0 || progress.backfilled > 0 {
        services::log!(
            SERVICE,
            "ledger {} leaves {} events {} backfilled {} without_events {}",
            progress.state.ledger,
            progress.state.next_index,
            progress.events,
            progress.backfilled,
            progress.lost
        );
    }
}

async fn follow(shared: Arc<Shared>, mut indexer: Indexer, period: Duration) {
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut trouble = String::new();
    loop {
        interval.tick().await;
        match indexer.advance().await {
            Ok(progress) => {
                report(&progress);
                trouble.clear();
                shared.publish(&indexer, progress.state);
            }
            Err(error) => {
                let text = error.to_string();
                if text != trouble {
                    services::log!(SERVICE, "{text}");
                    trouble = text;
                }
                if matches!(
                    error,
                    SyncError::RootMismatch { .. } | SyncError::ConflictingEvent { .. }
                ) {
                    shared.withdraw();
                }
            }
        }
    }
}

fn setting(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

async fn run() -> Result<(), Box<dyn Error>> {
    let deployment = Deployment::load(&PathBuf::from(setting("TACITA_DEPLOYMENT", DEFAULT_DEPLOYMENT)))?;
    let listen: SocketAddr = setting("TACITA_INDEXER_LISTEN", DEFAULT_LISTEN).parse()?;
    let database = PathBuf::from(setting("TACITA_INDEXER_DATABASE", DEFAULT_DATABASE));
    let period: u64 = setting("TACITA_INDEXER_POLL_MS", &DEFAULT_POLL_MILLISECONDS.to_string()).parse()?;
    let context = deployment.context()?;
    let replacement = std::env::var("TACITA_RPC_URL").ok();
    let urls = deployment.rpc_servers(replacement.as_deref());
    let rpc = Rpc::new(SERVICE, &urls, &deployment.network_passphrase)?;
    rpc.pin().await?;
    let writer = Store::open(&database)?;
    let contents = writer.load(&deployment.pool, deployment.deployed_ledger)?;
    let source = Source {
        rpc,
        pool: deployment.pool.parse().map_err(|_| "pool address is invalid")?,
        pool_text: deployment.pool.clone(),
    };
    let indexer = Indexer::new(source, writer, contents)?;
    let shared = Arc::new(Shared {
        network: Hex32(context.network),
        pool: deployment.pool,
        verified: RwLock::new(None),
        reader: Mutex::new(Store::open(&database)?),
        reads: Semaphore::new(CONCURRENT_READS),
    });
    let router = Router::new()
        .route(STATUS_PATH, get(status))
        .route(LEAVES_PATH, get(leaves))
        .route(EVENTS_PATH, get(events))
        .fallback(unknown_path)
        .method_not_allowed_fallback(unknown_method)
        .layer(cors())
        .with_state(Arc::clone(&shared));
    let listener = tokio::net::TcpListener::bind(listen).await?;
    services::log!(SERVICE, "listening on {}", listener.local_addr()?);
    let shutdown = shutdown_signal()?;
    let follower = tokio::spawn(follow(shared, indexer, Duration::from_millis(period.max(1))));
    axum::serve(listener, router).with_graceful_shutdown(shutdown).await?;
    follower.abort();
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{SERVICE}: {error}");
            ExitCode::FAILURE
        }
    }
}
