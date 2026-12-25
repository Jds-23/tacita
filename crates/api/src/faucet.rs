use serde::{Deserialize, Serialize};

use crate::encoding::{Amount, Hex32};

pub const FAUCET_PATH: &str = "/v1/faucet";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaucetStatus {
    pub network: Hex32,
    pub pool: String,
    pub account: String,
    pub asset: u32,
    pub amount: Amount,
    pub remaining: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaucetRequest {
    pub asset: u32,
    pub inner: Hex32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaucetResponse {
    pub transaction: Hex32,
}
