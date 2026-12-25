use core::fmt;
use std::collections::BTreeMap;
use std::path::Path;

use api::pool::SpendCall;
use serde::Deserialize;
use services::deployment::Asset;

const ACCOUNT_RESERVE_STROOPS: u64 = 10_000_000;
const MAXIMUM_CHANNELS: u8 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Transfer,
    Withdraw,
    Swap,
}

impl Kind {
    pub fn of(call: &SpendCall) -> Self {
        match call {
            SpendCall::Transfer { .. } => Self::Transfer,
            SpendCall::Withdraw { .. } => Self::Withdraw,
            SpendCall::Swap { .. } => Self::Swap,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Transfer => "transfer",
            Self::Withdraw => "withdraw",
            Self::Swap => "swap",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaximumCost {
    pub transfer: u64,
    pub withdraw: u64,
    pub swap: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Price {
    pub withdraw: u64,
    pub swap: u64,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerMinute {
    pub client: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub channels: u8,
    pub channel_minimum_stroops: i64,
    pub channel_target_stroops: i64,
    pub inclusion_fee_stroops: u32,
    pub maximum_cost_stroops: MaximumCost,
    pub fee_stroops: Price,
    pub sponsored_stroops_per_day: u64,
    pub stroops_per_whole_asset: BTreeMap<u32, u64>,
    pub quote_ledgers: u32,
    pub quotes_per_minute: PerMinute,
    pub submissions_per_minute: PerMinute,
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
        if policy.channels == 0 || policy.channels > MAXIMUM_CHANNELS {
            return Err(PolicyError::Invalid("channels"));
        }
        if policy.channel_minimum_stroops <= 0 || policy.channel_target_stroops < policy.channel_minimum_stroops {
            return Err(PolicyError::Invalid("channel balances"));
        }
        let kinds = [Kind::Transfer, Kind::Withdraw, Kind::Swap];
        let most_expensive = kinds
            .map(|kind| policy.maximum_cost(kind))
            .into_iter()
            .max()
            .unwrap_or(0);
        if most_expensive.saturating_add(ACCOUNT_RESERVE_STROOPS) > policy.channel_minimum_stroops.unsigned_abs() {
            return Err(PolicyError::Invalid("channel minimum does not cover one transaction"));
        }
        if policy.stroops_per_whole_asset.values().any(|value| *value == 0) {
            return Err(PolicyError::Invalid("asset value"));
        }
        if policy.quote_ledgers <= crate::check::MINIMUM_REMAINING_LEDGERS {
            return Err(PolicyError::Invalid("quote length"));
        }
        for limit in [policy.quotes_per_minute, policy.submissions_per_minute] {
            if limit.client == 0 || limit.total == 0 {
                return Err(PolicyError::Invalid("rate limit"));
            }
        }
        Ok(policy)
    }

    pub fn maximum_cost(&self, kind: Kind) -> u64 {
        match kind {
            Kind::Transfer => self.maximum_cost_stroops.transfer,
            Kind::Withdraw => self.maximum_cost_stroops.withdraw,
            Kind::Swap => self.maximum_cost_stroops.swap,
        }
    }

    pub fn fee(&self, kind: Kind, asset: &Asset) -> Option<u64> {
        let price = match kind {
            Kind::Transfer => return Some(0),
            Kind::Withdraw => self.fee_stroops.withdraw,
            Kind::Swap => self.fee_stroops.swap,
        };
        let value = u128::from(*self.stroops_per_whole_asset.get(&asset.id)?);
        let scaled = u128::from(price).checked_mul(10u128.checked_pow(asset.decimals)?)?;
        u64::try_from(scaled.div_ceil(value)).ok()
    }
}
