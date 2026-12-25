use core::fmt;
use core::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use stellar_xdr::{LedgerEntryData, LedgerKey, Limits, ReadXdr, WriteXdr};

pub const INVALID_REQUEST: i64 = -32600;
pub const EVENTS_PER_PAGE: usize = 1000;
pub const LEDGERS_PER_SCAN: u32 = 10_000;
pub const MAXIMUM_KEYS: usize = 200;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const XDR_DEPTH: u32 = 500;
const XDR_BYTES: usize = 8 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RpcError {
    Transport,
    Status(u16),
    Malformed,
    Remote(i64),
    OtherNetwork,
}

impl fmt::Display for RpcError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport => formatter.write_str("RPC is unreachable"),
            Self::Status(status) => write!(formatter, "RPC answered with status {status}"),
            Self::Malformed => formatter.write_str("RPC answer is malformed"),
            Self::Remote(code) => write!(formatter, "RPC error {code}"),
            Self::OtherNetwork => formatter.write_str("RPC serves another network"),
        }
    }
}

impl std::error::Error for RpcError {}

#[derive(Deserialize)]
struct Reply {
    result: Option<Value>,
    error: Option<RemoteError>,
}

#[derive(Deserialize)]
struct RemoteError {
    code: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub latest_ledger: u32,
    pub oldest_ledger: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Network {
    passphrase: String,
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
    pub result_xdr: Option<String>,
}

#[derive(Serialize)]
struct Call<'a> {
    jsonrpc: &'static str,
    id: u32,
    method: &'a str,
    params: Value,
}

#[derive(Debug, Clone)]
pub struct Rpc {
    http: reqwest::Client,
    url: String,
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
    pub fn new(url: &str) -> Result<Self, RpcError> {
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| RpcError::Transport)?;
        Ok(Self {
            http,
            url: url.to_owned(),
        })
    }

    async fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T, RpcError> {
        let call = Call {
            jsonrpc: "2.0",
            id: 1,
            method,
            params,
        };
        let response = self
            .http
            .post(&self.url)
            .json(&call)
            .send()
            .await
            .map_err(|_| RpcError::Transport)?;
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

    pub async fn require_network(&self, passphrase: &str) -> Result<(), RpcError> {
        let network: Network = self.call("getNetwork", json!({})).await?;
        if network.passphrase == passphrase {
            Ok(())
        } else {
            Err(RpcError::OtherNetwork)
        }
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
        let reply: EntriesReply = self.call("getLedgerEntries", json!({ "keys": encoded })).await?;
        let found = reply
            .entries
            .unwrap_or_default()
            .iter()
            .map(|entry| Ok((decode_xdr(&entry.key)?, decode_xdr(&entry.xdr)?)))
            .collect::<Result<Vec<_>, RpcError>>()?;
        Ok(Entries {
            ledger: reply.latest_ledger,
            found,
        })
    }

    pub async fn simulate(&self, transaction: &str) -> Result<Simulation, RpcError> {
        self.call("simulateTransaction", json!({ "transaction": transaction }))
            .await
    }

    pub async fn send(&self, transaction: &str) -> Result<Sent, RpcError> {
        self.call("sendTransaction", json!({ "transaction": transaction }))
            .await
    }

    pub async fn transaction(&self, hash: &str) -> Result<TransactionReply, RpcError> {
        self.call("getTransaction", json!({ "hash": hash })).await
    }
}
