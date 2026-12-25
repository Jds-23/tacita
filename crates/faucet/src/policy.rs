use core::fmt;
use std::path::Path;

use serde::Deserialize;
use services::limits::Limit;

use crate::pay::AMOUNT_STROOPS;

pub const ACCOUNT_RESERVE_STROOPS: u64 = 10_000_000;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub requests_per_minute: Limit,
    pub deposits_per_day: Limit,
    pub waiting: usize,
    pub inclusion_fee_stroops: u32,
    pub maximum_cost_stroops: u32,
    pub low_balance_stroops: u64,
}

#[derive(Debug)]
pub enum PolicyError {
    Unreadable(std::io::Error),
    Malformed(serde_json::Error),
    Invalid(&'static str),
}

impl fmt::Display for PolicyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(error) => write!(formatter, "cannot read the policy: {error}"),
            Self::Malformed(error) => write!(formatter, "malformed policy: {error}"),
            Self::Invalid(reason) => write!(formatter, "invalid policy: {reason}"),
        }
    }
}

impl std::error::Error for PolicyError {}

impl Policy {
    pub fn load(path: &Path) -> Result<Self, PolicyError> {
        let text = std::fs::read_to_string(path).map_err(PolicyError::Unreadable)?;
        let policy: Self = serde_json::from_str(&text).map_err(PolicyError::Malformed)?;
        if !policy.requests_per_minute.is_usable() || !policy.deposits_per_day.is_usable() {
            return Err(PolicyError::Invalid("limits"));
        }
        if policy.waiting == 0 {
            return Err(PolicyError::Invalid("waiting"));
        }
        if policy.maximum_cost_stroops <= policy.inclusion_fee_stroops {
            return Err(PolicyError::Invalid("maximum cost"));
        }
        if policy.low_balance_stroops < policy.needed(1) {
            return Err(PolicyError::Invalid("low balance does not cover one deposit"));
        }
        Ok(policy)
    }

    fn deposit_stroops(&self) -> u64 {
        AMOUNT_STROOPS + u64::from(self.maximum_cost_stroops)
    }

    pub fn needed(&self, deposits: u32) -> u64 {
        ACCOUNT_RESERVE_STROOPS + self.deposit_stroops() * u64::from(deposits)
    }

    pub fn affordable(&self, balance: u64) -> u32 {
        let spendable = balance.saturating_sub(ACCOUNT_RESERVE_STROOPS);
        u32::try_from(spendable / self.deposit_stroops()).unwrap_or(u32::MAX)
    }
}
