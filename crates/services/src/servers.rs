use core::fmt;
use core::sync::atomic::{AtomicUsize, Ordering};
use core::time::Duration;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

use crate::rpc::{Health, RpcError};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const CHECK_TIMEOUT: Duration = Duration::from_secs(4);
const CHECK_PERIOD: Duration = Duration::from_secs(10);
const SHORTEST_REST: Duration = Duration::from_secs(15);
const LONGEST_REST: Duration = Duration::from_secs(60);
const SURVEY_PERIOD: Duration = Duration::from_secs(30);
const OBSERVATION_LIFETIME: Duration = Duration::from_secs(90);
const MAXIMUM_LAG_LEDGERS: u32 = 6;
const SUSPICIOUS_AGE_SECONDS: u64 = 60;
const NONE_IN_USE: usize = usize::MAX;

#[derive(Serialize)]
struct Call<'a> {
    jsonrpc: &'static str,
    id: u32,
    method: &'a str,
    params: &'a Value,
}

#[derive(Deserialize)]
struct Reply {
    result: Option<Value>,
    error: Option<RemoteError>,
}

#[derive(Deserialize)]
struct RemoteError {
    code: i64,
}

#[derive(Deserialize)]
struct Network {
    passphrase: String,
}

#[derive(Debug)]
struct Condition {
    is_usable: bool,
    checked: Option<Instant>,
    rests_until: Instant,
    rest: Duration,
    observed: Option<Observation>,
}

#[derive(Debug, Clone, Copy)]
struct Observation {
    ledger: u32,
    at: Instant,
}

#[derive(Debug)]
struct Check {
    started: Instant,
    result: Result<(), RpcError>,
}

#[derive(Debug)]
struct Server {
    url: String,
    condition: Mutex<Condition>,
    last_check: tokio::sync::Mutex<Option<Check>>,
}

#[derive(Debug)]
pub struct Servers {
    service: &'static str,
    passphrase: String,
    http: reqwest::Client,
    servers: Vec<Server>,
    in_use: AtomicUsize,
    surveyed: tokio::sync::Mutex<Option<Instant>>,
}

fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn may_be_old(health: &Health) -> bool {
    let closed = health.latest_ledger_close_time.as_deref();
    closed
        .and_then(|text| text.parse::<u64>().ok())
        .is_none_or(|closed| closed.saturating_add(SUSPICIOUS_AGE_SECONDS) < unix_time())
}

impl Server {
    fn new(url: String) -> Self {
        Self {
            url,
            condition: Mutex::new(Condition {
                is_usable: true,
                checked: None,
                rests_until: Instant::now(),
                rest: SHORTEST_REST,
                observed: None,
            }),
            last_check: tokio::sync::Mutex::new(None),
        }
    }

    fn with<T>(&self, change: impl FnOnce(&mut Condition) -> T) -> T {
        change(&mut self.condition.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn is_usable(&self) -> bool {
        self.with(|condition| condition.is_usable)
    }

    fn is_rested(&self) -> bool {
        self.with(|condition| Instant::now() >= condition.rests_until)
    }

    fn is_checked(&self) -> bool {
        self.with(|condition| condition.is_usable && condition.checked.is_some_and(|at| at.elapsed() < CHECK_PERIOD))
    }

    fn fail(&self) -> bool {
        self.with(|condition| {
            let now = Instant::now();
            let is_new = condition.is_usable || now >= condition.rests_until;
            if is_new {
                condition.is_usable = false;
                condition.rests_until = now + condition.rest;
                condition.rest = (condition.rest * 2).min(LONGEST_REST);
            }
            is_new
        })
    }

    fn pass(&self) {
        self.with(|condition| {
            condition.is_usable = true;
            condition.checked = Some(Instant::now());
        });
    }

    fn observe(&self, ledger: u32) {
        let at = Instant::now();
        self.with(|condition| condition.observed = Some(Observation { ledger, at }));
    }

    fn observed_ledger(&self) -> Option<u32> {
        let observed = self.with(|condition| condition.observed)?;
        (observed.at.elapsed() < OBSERVATION_LIFETIME).then_some(observed.ledger)
    }

    fn succeed(&self) {
        self.with(|condition| condition.rest = SHORTEST_REST);
    }
}

impl Servers {
    pub fn new(service: &'static str, urls: &[String], passphrase: &str) -> Result<Self, RpcError> {
        if urls.is_empty() {
            return Err(RpcError::NoServer);
        }
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| RpcError::Transport)?;
        Ok(Self {
            service,
            passphrase: passphrase.to_owned(),
            http,
            servers: urls.iter().cloned().map(Server::new).collect(),
            in_use: AtomicUsize::new(NONE_IN_USE),
            surveyed: tokio::sync::Mutex::new(None),
        })
    }

    pub fn count(&self) -> usize {
        self.servers.len()
    }

    async fn post<T: DeserializeOwned>(
        &self,
        server: &Server,
        timeout: Duration,
        method: &str,
        params: &Value,
    ) -> Result<T, RpcError> {
        let call = Call {
            jsonrpc: "2.0",
            id: 1,
            method,
            params,
        };
        let request = self.http.post(&server.url).timeout(timeout).json(&call);
        let response = request.send().await.map_err(|_| RpcError::Transport)?;
        let status = response.status();
        if !status.is_success() {
            return Err(RpcError::Status(status.as_u16()));
        }
        let reply: Reply = response.json().await.map_err(|error| {
            if error.is_decode() {
                RpcError::Malformed
            } else {
                RpcError::Transport
            }
        })?;
        match (reply.result, reply.error) {
            (_, Some(error)) => Err(RpcError::Remote(error.code)),
            (Some(result), None) => serde_json::from_value(result).map_err(|_| RpcError::Malformed),
            (None, None) => Err(RpcError::Malformed),
        }
    }

    async fn observe(&self, position: usize) -> Result<Health, RpcError> {
        let server = &self.servers[position];
        let params = json!({});
        let (network, health) = tokio::try_join!(
            self.post::<Network>(server, CHECK_TIMEOUT, "getNetwork", &params),
            self.post::<Health>(server, CHECK_TIMEOUT, "getHealth", &params),
        )?;
        if network.passphrase != self.passphrase {
            return Err(RpcError::OtherNetwork);
        }
        server.observe(health.latest_ledger);
        Ok(health)
    }

    pub fn observe_ledger(&self, position: usize, ledger: u32) {
        self.servers[position].observe(ledger);
    }

    pub fn highest_ledger(&self) -> u32 {
        let observed = self.servers.iter().filter_map(Server::observed_ledger);
        observed.max().unwrap_or(0)
    }

    async fn survey(self: &Arc<Self>, asking: usize) {
        let mut surveyed = self.surveyed.lock().await;
        if surveyed.is_some_and(|at| at.elapsed() < SURVEY_PERIOD) {
            return;
        }
        let others = (0..self.count()).filter(|position| *position != asking);
        let observations: Vec<_> = others
            .map(|position| {
                let servers = Arc::clone(self);
                tokio::spawn(async move { servers.observe(position).await.is_ok() })
            })
            .collect();
        for observation in observations {
            let _ = observation.await;
        }
        *surveyed = Some(Instant::now());
    }

    async fn examine(self: &Arc<Self>, position: usize) -> Result<(), RpcError> {
        let health = self.observe(position).await?;
        if may_be_old(&health) {
            self.survey(position).await;
        }
        if health.latest_ledger.saturating_add(MAXIMUM_LAG_LEDGERS) < self.highest_ledger() {
            return Err(RpcError::Behind);
        }
        Ok(())
    }

    async fn check(self: &Arc<Self>, position: usize) -> Result<(), RpcError> {
        let server = &self.servers[position];
        let asked = Instant::now();
        let mut last_check = server.last_check.lock().await;
        if server.is_checked() {
            return Ok(());
        }
        if let Some(check) = last_check.as_ref().filter(|check| check.started >= asked) {
            return check.result.clone();
        }
        let started = Instant::now();
        let result = self.examine(position).await;
        match &result {
            Ok(()) => server.pass(),
            Err(error) => self.reject(position, error),
        }
        *last_check = Some(Check {
            started,
            result: result.clone(),
        });
        result
    }

    fn start_check(self: &Arc<Self>, position: usize) -> JoinHandle<Result<(), RpcError>> {
        let servers = Arc::clone(self);
        tokio::spawn(async move { servers.check(position).await })
    }

    fn revisit_preferred(self: &Arc<Self>, chosen: usize) {
        for (position, server) in self.servers.iter().enumerate().take(chosen) {
            if !server.is_usable() && server.is_rested() && server.last_check.try_lock().is_ok() {
                self.start_check(position);
            }
        }
    }

    pub async fn choose(self: &Arc<Self>) -> Result<usize, RpcError> {
        let mut failure = None;
        let mut resting = Vec::new();
        for (position, server) in self.servers.iter().enumerate() {
            if !server.is_usable() {
                resting.push(position);
                continue;
            }
            match self.check(position).await {
                Ok(()) => {
                    self.revisit_preferred(position);
                    return Ok(self.use_server(position));
                }
                Err(error) => failure = failure.or(Some(error)),
            }
        }
        let checks: Vec<_> = resting
            .into_iter()
            .map(|position| (position, self.start_check(position)))
            .collect();
        for (position, check) in checks {
            match check.await.unwrap_or(Err(RpcError::Transport)) {
                Ok(()) => return Ok(self.use_server(position)),
                Err(error) => failure = failure.or(Some(error)),
            }
        }
        Err(failure.unwrap_or(RpcError::NoServer))
    }

    pub async fn reachable(self: &Arc<Self>) -> Vec<usize> {
        let checks: Vec<_> = (0..self.count()).map(|position| self.start_check(position)).collect();
        let mut reachable = Vec::new();
        for (position, check) in checks.into_iter().enumerate() {
            if matches!(check.await, Ok(Ok(()))) {
                reachable.push(position);
            }
        }
        reachable
    }

    pub fn reject(&self, position: usize, error: &impl fmt::Display) {
        if self.servers[position].fail() {
            crate::log!(
                self.service,
                "RPC server {} of {} failed: {error}",
                position + 1,
                self.count()
            );
        }
    }

    fn use_server(&self, position: usize) -> usize {
        if self.in_use.swap(position, Ordering::Relaxed) != position && self.count() > 1 {
            crate::log!(self.service, "using RPC server {} of {}", position + 1, self.count());
        }
        position
    }

    pub async fn ask<T: DeserializeOwned>(&self, position: usize, method: &str, params: &Value) -> Result<T, RpcError> {
        let server = &self.servers[position];
        let answer = self.post(server, REQUEST_TIMEOUT, method, params).await;
        match &answer {
            Err(error) if error.is_server_fault() => self.reject(position, error),
            _ => server.succeed(),
        }
        answer
    }
}
