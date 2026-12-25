use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

use crate::mock::Mock;

const SILENCE: Duration = Duration::from_secs(120);
const BODY_LIMIT: usize = 8 << 20;
const SERVER_ERROR: i64 = -32603;
const INVALID_REQUEST: i64 = -32600;
const OTHER_PASSPHRASE: &str = "Public Global Stellar Network ; September 2015";
const BROKEN_XDR: &str = "AAAA";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    None,
    Unreachable,
    Silent,
    Status,
    Error,
    Page,
    EmptyResult,
    BrokenXdr,
    OtherNetwork,
    OtherRoot,
    Behind(u32),
    ShortHistory(u32),
    LosesSends,
    DiesAfterSend,
    DiesAfterFirstPage,
    ForgetsTransactions { claims_history: bool },
}

#[derive(Debug, Clone)]
pub struct Asked {
    pub method: String,
    pub params: Value,
}

#[derive(Clone)]
pub struct Front {
    mock: Mock,
    fault: Arc<watch::Sender<Fault>>,
    asked: Arc<Mutex<Vec<Asked>>>,
    pub url: String,
}

fn failure(code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": code, "message": message } })
}

async fn relay(mut client: TcpStream, server: SocketAddr, mut fault: watch::Receiver<Fault>) {
    if *fault.borrow_and_update() == Fault::Unreachable {
        return;
    }
    let Ok(mut upstream) = TcpStream::connect(server).await else {
        return;
    };
    let copy = tokio::io::copy_bidirectional(&mut client, &mut upstream);
    tokio::select! {
        _ = copy => {}
        _ = fault.wait_for(|fault| *fault == Fault::Unreachable) => {}
    }
}

fn break_entries(result: &mut Value) {
    if let Some(entries) = result["entries"].as_array_mut() {
        for entry in entries {
            entry["xdr"] = json!(BROKEN_XDR);
        }
    }
}

async fn answer(State(front): State<Front>, Json(request): Json<Value>) -> Response {
    let method = request["method"].as_str().unwrap_or_default().to_owned();
    let params = request["params"].clone();
    front.asked().push(Asked {
        method: method.clone(),
        params: params.clone(),
    });
    let fault = *front.fault.borrow();
    match (fault, method.as_str()) {
        (Fault::Silent, _) => tokio::time::sleep(SILENCE).await,
        (Fault::Status, _) => return StatusCode::BAD_GATEWAY.into_response(),
        (Fault::Error, _) => return Json(failure(SERVER_ERROR, "internal error")).into_response(),
        (Fault::Page, _) => return "<html>maintenance</html>".into_response(),
        (Fault::EmptyResult, _) => return Json(json!({ "jsonrpc": "2.0", "id": 1, "result": {} })).into_response(),
        (Fault::DiesAfterFirstPage, "getEvents") if params["pagination"]["cursor"].is_string() => {
            front.set(Fault::Unreachable);
        }
        (Fault::ShortHistory(oldest), "getEvents")
            if params["startLedger"]
                .as_u64()
                .is_some_and(|first| first < u64::from(oldest)) =>
        {
            return Json(failure(INVALID_REQUEST, "startLedger must be within the ledger range")).into_response();
        }
        _ => {}
    }
    let (asked, lag) = (
        method.clone(),
        if let Fault::Behind(ledgers) = fault { ledgers } else { 0 },
    );
    let reply = front
        .mock
        .run(move |ledger| {
            if fault == Fault::OtherRoot {
                ledger.other_root = Some([1; 32]);
            }
            let reply = if lag > 0 {
                ledger.answer_behind(lag, &asked, &params)
            } else {
                ledger.answer(&asked, &params)
            };
            if fault == Fault::OtherRoot {
                ledger.other_root = None;
            }
            reply
        })
        .await;
    let mut result = match reply {
        Ok(result) => result,
        Err((code, message)) => return Json(failure(code, &message)).into_response(),
    };
    match (fault, method.as_str()) {
        (Fault::OtherNetwork, "getNetwork") => result["passphrase"] = json!(OTHER_PASSPHRASE),
        (Fault::BrokenXdr, _) => break_entries(&mut result),
        (Fault::ShortHistory(oldest), "getHealth") => result["oldestLedger"] = json!(oldest),
        (Fault::LosesSends, "sendTransaction") => return StatusCode::GATEWAY_TIMEOUT.into_response(),
        (Fault::DiesAfterSend, "sendTransaction") => {
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(50)).await;
                front.set(Fault::Unreachable);
            });
        }
        (Fault::ForgetsTransactions { claims_history }, "getTransaction") => {
            let latest: u64 = result["latestLedgerCloseTime"]
                .as_str()
                .and_then(|time| time.parse().ok())
                .expect("close time");
            let later = latest + 10_000;
            result["status"] = json!("NOT_FOUND");
            result["latestLedgerCloseTime"] = json!(later.to_string());
            if !claims_history {
                result["oldestLedgerCloseTime"] = json!((later - 10).to_string());
            }
        }
        _ => {}
    }
    Json(json!({ "jsonrpc": "2.0", "id": 1, "result": result })).into_response()
}

impl Front {
    pub async fn start(mock: &Mock, fault: Fault) -> Self {
        let local = SocketAddr::from(([127, 0, 0, 1], 0));
        let gate = TcpListener::bind(local).await.expect("front port");
        let listener = TcpListener::bind(local).await.expect("inner port");
        let server = listener.local_addr().expect("inner address");
        let (sender, receiver) = watch::channel(fault);
        let front = Self {
            mock: mock.clone(),
            fault: Arc::new(sender),
            asked: Arc::default(),
            url: format!("http://{}", gate.local_addr().expect("front address")),
        };
        let router = Router::new()
            .route("/", post(answer))
            .layer(axum::extract::DefaultBodyLimit::max(BODY_LIMIT))
            .with_state(front.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        tokio::spawn(async move {
            while let Ok((client, _)) = gate.accept().await {
                tokio::spawn(relay(client, server, receiver.clone()));
            }
        });
        front
    }

    pub fn set(&self, fault: Fault) {
        self.fault.send_replace(fault);
    }

    pub fn asked(&self) -> std::sync::MutexGuard<'_, Vec<Asked>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn count(&self, method: &str) -> usize {
        self.asked().iter().filter(|asked| asked.method == method).count()
    }

    pub fn work(&self) -> usize {
        let is_check = |asked: &&Asked| matches!(asked.method.as_str(), "getHealth" | "getNetwork");
        self.asked().iter().filter(|asked| !is_check(asked)).count()
    }
}
