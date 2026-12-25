use serde::{Deserialize, Serialize};

use crate::encoding::{Amount, Hex32};
pub use crate::pool::SpendCall;

pub const QUOTE_PATH: &str = "/v1/quote";
pub const SUBMIT_PATH: &str = "/v1/submit";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum QuoteRequest {
    Transfer,
    Withdraw { asset: u32 },
    Swap { asset: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuoteResponse {
    pub relayer: String,
    pub fee: Amount,
    pub expiry_ledger: u32,
}

pub type SubmitRequest = SpendCall;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmitResponse {
    pub transaction: Hex32,
}
