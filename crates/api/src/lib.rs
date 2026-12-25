pub mod encoding;
pub mod faucet;
pub mod indexer;
pub mod pool;
pub mod relayer;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    MalformedRequest,
    UnsupportedAsset,
    FeeTooLow,
    Expired,
    UnknownRoot,
    NullifierSpent,
    NullifierPending,
    DuplicateCommitment,
    SimulationFailed,
    RateLimited,
    OutOfRange,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErrorBody {
    pub error: ErrorCode,
}
