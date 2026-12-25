use serde::{Deserialize, Serialize};

use crate::encoding::Hex32;
use crate::pool::PoolEvent;

pub const STATUS_PATH: &str = "/v1/status";
pub const LEAVES_PATH: &str = "/v1/leaves";
pub const EVENTS_PATH: &str = "/v1/events";
pub const MAXIMUM_LEAVES: u32 = 4096;
pub const MAXIMUM_EVENTS: u32 = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusResponse {
    pub network: Hex32,
    pub pool: String,
    pub ledger: u32,
    pub next_index: u32,
    pub root: Hex32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RangeQuery {
    pub from: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeavesResponse {
    pub from: u32,
    pub leaves: Vec<Hex32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventsResponse {
    pub next_index: u32,
    pub events: Vec<PoolEvent>,
}
