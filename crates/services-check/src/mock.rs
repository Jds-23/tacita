use std::net::SocketAddr;
use std::sync::mpsc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use services::xdr::ScAddress;
use tokio::sync::oneshot;

use crate::ledger::Ledger;

const CLOSE_PERIOD: Duration = Duration::from_millis(400);
const THREAD_STACK_BYTES: usize = 64 << 20;

type Job = Box<dyn FnOnce(&mut Ledger) + Send>;

#[derive(Clone)]
pub struct Mock {
    jobs: mpsc::Sender<Job>,
    pub url: String,
}

fn run_ledger(settings: &str, jobs: &mpsc::Receiver<Job>) {
    let mut ledger = Ledger::new(settings);
    let mut closed = std::time::Instant::now();
    loop {
        match jobs.recv_timeout(CLOSE_PERIOD.saturating_sub(closed.elapsed())) {
            Ok(job) => job(&mut ledger),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        if closed.elapsed() >= CLOSE_PERIOD {
            closed = std::time::Instant::now();
            if ledger.is_closing {
                ledger.close();
            }
        }
    }
}

async fn answer(State(mock): State<Mock>, Json(request): Json<Value>) -> Json<Value> {
    let reply = mock
        .run(move |ledger| {
            let method = request["method"].as_str().unwrap_or_default().to_owned();
            ledger.answer(&method, &request["params"])
        })
        .await;
    Json(match reply {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": 1, "result": result }),
        Err((code, message)) => json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": code, "message": message } }),
    })
}

#[derive(serde::Deserialize)]
struct Funding {
    addr: String,
}

async fn friendbot(State(mock): State<Mock>, Query(funding): Query<Funding>) -> StatusCode {
    let Ok(ScAddress::Account(account)) = funding.addr.parse() else {
        return StatusCode::BAD_REQUEST;
    };
    if mock.run(move |ledger| ledger.friendbot(&account)).await {
        StatusCode::OK
    } else {
        StatusCode::BAD_REQUEST
    }
}

impl Mock {
    pub async fn start(settings: String) -> Self {
        let (jobs, received) = mpsc::channel();
        std::thread::Builder::new()
            .stack_size(THREAD_STACK_BYTES)
            .spawn(move || run_ledger(&settings, &received))
            .expect("mock ledger thread starts");
        let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .expect("mock port");
        let mock = Self {
            jobs,
            url: format!("http://{}", listener.local_addr().expect("mock address")),
        };
        let router = Router::new()
            .route("/", post(answer))
            .route("/friendbot", get(friendbot))
            .layer(axum::extract::DefaultBodyLimit::max(8 << 20))
            .with_state(mock.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        mock
    }

    pub async fn run<T: Send + 'static>(&self, job: impl FnOnce(&mut Ledger) -> T + Send + 'static) -> T {
        let (sender, receiver) = oneshot::channel();
        self.jobs
            .send(Box::new(move |ledger| {
                let _ = sender.send(job(ledger));
            }))
            .expect("mock ledger is running");
        receiver.await.expect("mock ledger answers")
    }
}
