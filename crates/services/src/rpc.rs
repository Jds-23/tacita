use core::fmt;
use std::sync::Arc;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use stellar_xdr::{LedgerEntryData, LedgerKey, Limits, ReadXdr, WriteXdr};

use crate::servers::Servers;

pub const INVALID_REQUEST: i64 = -32600;
const INVALID_PARAMETERS: i64 = -32602;
pub const EVENTS_PER_PAGE: usize = 1000;
pub const LEDGERS_PER_SCAN: u32 = 10_000;
pub const MAXIMUM_KEYS: usize = 200;
const XDR_DEPTH: u32 = 500;
const XDR_BYTES: usize = 8 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RpcError {
    Transport,
    Status(u16),
    Malformed,
    Remote(i64),
    OtherNetwork,
    Behind,
    NoServer,
}

impl fmt::Display for RpcError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport => formatter.write_str("RPC is unreachable"),
            Self::Status(status) => write!(formatter, "RPC answered with status {status}"),
            Self::Malformed => formatter.write_str("RPC answer is malformed"),
            Self::Remote(code) => write!(formatter, "RPC error {code}"),
            Self::OtherNetwork => formatter.write_str("RPC serves another network"),
            Self::Behind => formatter.write_str("RPC is behind the network"),
            Self::NoServer => formatter.write_str("no RPC server is configured"),
        }
    }
}

impl std::error::Error for RpcError {}

impl RpcError {
    pub fn is_server_fault(&self) -> bool {
        !matches!(self, Self::Remote(INVALID_REQUEST | INVALID_PARAMETERS))
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub latest_ledger: u32,
    pub oldest_ledger: u32,
    pub latest_ledger_close_time: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventRecord {
    pub ledger: u32,
    pub contract_id: String,
    pub tx_hash: String,
    pub topic: Vec<String>,
    pub value: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventPage {
    pub events: Vec<EventRecord>,
    pub latest_ledger: u32,
    pub cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EntriesReply {
    #[serde(default)]
    entries: Option<Vec<EntryRecord>>,
    latest_ledger: u32,
}

#[derive(Deserialize)]
struct EntryRecord {
    key: String,
    xdr: String,
}

pub struct Entries {
    pub ledger: u32,
    pub found: Vec<(LedgerKey, LedgerEntryData)>,
}

impl Entries {
    pub fn get(&self, key: &LedgerKey) -> Option<&LedgerEntryData> {
        self.found
            .iter()
            .find(|(candidate, _)| candidate == key)
            .map(|(_, entry)| entry)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SimulatedResult {
    pub auth: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Simulation {
    pub error: Option<String>,
    pub min_resource_fee: Option<String>,
    pub transaction_data: Option<String>,
    pub results: Option<Vec<SimulatedResult>>,
    pub restore_preamble: Option<Value>,
}

impl Simulation {
    pub fn is_complete(&self) -> bool {
        let is_priced = self.transaction_data.is_some() && self.min_resource_fee.is_some();
        self.error.is_some() || (is_priced && self.results.is_some())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SendStatus {
    Pending,
    Duplicate,
    TryAgainLater,
    Error,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub status: SendStatus,
    pub error_result_xdr: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TransactionStatus {
    Success,
    Failed,
    NotFound,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionReply {
    pub status: TransactionStatus,
    pub latest_ledger_close_time: String,
    pub oldest_ledger_close_time: Option<String>,
    pub result_xdr: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Rpc {
    servers: Arc<Servers>,
    pinned: Option<usize>,
}

pub fn xdr_limits() -> Limits {
    Limits {
        depth: XDR_DEPTH,
        len: XDR_BYTES,
    }
}

pub fn decode_xdr<T: ReadXdr>(text: &str) -> Result<T, RpcError> {
    T::from_xdr_base64(text, xdr_limits()).map_err(|_| RpcError::Malformed)
}

pub fn encode_xdr<T: WriteXdr>(value: &T) -> Result<String, RpcError> {
    value.to_xdr_base64(xdr_limits()).map_err(|_| RpcError::Malformed)
}

impl Rpc {
    pub fn new(service: &'static str, urls: &[String], passphrase: &str) -> Result<Self, RpcError> {
        Ok(Self {
            servers: Arc::new(Servers::new(service, urls, passphrase)?),
            pinned: None,
        })
    }

    pub fn servers(&self) -> usize {
        self.servers.count()
    }

    pub async fn pin(&self) -> Result<Self, RpcError> {
        Ok(Self {
            servers: Arc::clone(&self.servers),
            pinned: Some(self.servers.choose().await?),
        })
    }

    pub async fn reachable(&self) -> Vec<Self> {
        let positions = self.servers.reachable().await;
        positions
            .into_iter()
            .map(|position| Self {
                servers: Arc::clone(&self.servers),
                pinned: Some(position),
            })
            .collect()
    }

    pub fn highest_ledger(&self) -> u32 {
        self.servers.highest_ledger()
    }

    pub fn reject(&self, error: &impl fmt::Display) {
        if let Some(position) = self.pinned {
            self.servers.reject(position, error);
        }
    }

    async fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T, RpcError> {
        self.call_decoded(method, params, Ok).await
    }

    async fn call_decoded<T: DeserializeOwned, D>(
        &self,
        method: &str,
        params: Value,
        decode: impl Fn(T) -> Result<D, RpcError>,
    ) -> Result<D, RpcError> {
        if let Some(position) = self.pinned {
            return self.ask(position, method, &params, &decode).await;
        }
        let mut failure = RpcError::NoServer;
        for _ in 0..self.servers.count() {
            let position = self.servers.choose().await?;
            match self.ask(position, method, &params, &decode).await {
                Err(error) if error.is_server_fault() => failure = error,
                answer => return answer,
            }
        }
        Err(failure)
    }

    async fn ask<T: DeserializeOwned, D>(
        &self,
        position: usize,
        method: &str,
        params: &Value,
        decode: impl Fn(T) -> Result<D, RpcError>,
    ) -> Result<D, RpcError> {
        let answer: Value = self.servers.ask(position, method, params).await?;
        let latest = answer.get("latestLedger").and_then(Value::as_u64);
        if let Some(ledger) = latest.and_then(|ledger| u32::try_from(ledger).ok()) {
            self.servers.observe_ledger(position, ledger);
        }
        let decoded = serde_json::from_value(answer)
            .map_err(|_| RpcError::Malformed)
            .and_then(decode);
        if let Err(error) = &decoded {
            self.servers.reject(position, error);
        }
        decoded
    }

    pub async fn health(&self) -> Result<Health, RpcError> {
        self.call("getHealth", json!({})).await
    }

    pub async fn events_between(&self, contract: &str, first: u32, last: u32) -> Result<EventPage, RpcError> {
        assert!(first <= last && last - first < LEDGERS_PER_SCAN);
        let params = json!({
            "startLedger": first,
            "endLedger": last + 1,
            "filters": [{ "type": "contract", "contractIds": [contract] }],
            "pagination": { "limit": EVENTS_PER_PAGE },
        });
        self.call("getEvents", params).await
    }

    pub async fn events_after(&self, contract: &str, cursor: &str) -> Result<EventPage, RpcError> {
        let params = json!({
            "filters": [{ "type": "contract", "contractIds": [contract] }],
            "pagination": { "limit": EVENTS_PER_PAGE, "cursor": cursor },
        });
        self.call("getEvents", params).await
    }

    pub async fn entries(&self, keys: &[LedgerKey]) -> Result<Entries, RpcError> {
        assert!(!keys.is_empty() && keys.len() <= MAXIMUM_KEYS);
        let encoded = keys.iter().map(encode_xdr).collect::<Result<Vec<_>, _>>()?;
        let params = json!({ "keys": encoded });
        self.call_decoded("getLedgerEntries", params, |reply: EntriesReply| {
            let entries = reply.entries.unwrap_or_default();
            let decoded = entries
                .iter()
                .map(|entry| Ok((decode_xdr(&entry.key)?, decode_xdr(&entry.xdr)?)));
            Ok(Entries {
                ledger: reply.latest_ledger,
                found: decoded.collect::<Result<_, RpcError>>()?,
            })
        })
        .await
    }

    pub async fn simulate(&self, transaction: &str) -> Result<Simulation, RpcError> {
        let params = json!({ "transaction": transaction });
        self.call_decoded("simulateTransaction", params, |simulation: Simulation| {
            if simulation.is_complete() {
                Ok(simulation)
            } else {
                Err(RpcError::Malformed)
            }
        })
        .await
    }

    pub async fn send(&self, transaction: &str) -> Result<Sent, RpcError> {
        assert!(
            self.pinned.is_some(),
            "a transaction is offered to one server at a time"
        );
        self.call("sendTransaction", json!({ "transaction": transaction }))
            .await
    }

    pub async fn transaction(&self, hash: &str) -> Result<TransactionReply, RpcError> {
        self.call("getTransaction", json!({ "hash": hash })).await
    }
}
