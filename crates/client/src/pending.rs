use api::encoding::Hex32;
use serde::{Deserialize, Serialize};

pub const MAXIMUM_EXPIRY_LEDGERS: u32 = 144;
pub const LEDGER_SECONDS: u32 = 5;

const MINUTE_SECONDS: u32 = 60;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Intent {
    #[default]
    New,
    Separate,
    Retry {
        id: Hex32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingSpend {
    pub id: Hex32,
    pub nullifiers: [Hex32; 2],
    pub commitments: [Hex32; 2],
    pub expiry_ledger: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Hold {
    #[default]
    Clear,
    Undated,
    Until {
        ledger: u32,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    #[serde(default)]
    pub spends: Vec<PendingSpend>,
    #[serde(default)]
    pub deposits: Vec<(u32, u32)>,
    #[serde(default)]
    pub used_first: Vec<Hex32>,
    #[serde(default)]
    pub hold: Hold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Landing {
    pub nullifiers: [Hex32; 2],
    pub commitments: [Hex32; 2],
    pub ledger: u32,
    pub transaction: Hex32,
    pub first_leaf: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpendStatus {
    Confirmed(Landing),
    Contradicted(Landing),
    Unresolved { expiry_ledger: u32 },
    Expired,
    Replaced,
}

impl SpendStatus {
    pub fn next_intent(&self, id: Hex32, first: Intent) -> Option<Intent> {
        match self {
            Self::Unresolved { .. } => Some(Intent::Retry { id }),
            Self::Expired => Some(first),
            Self::Confirmed(_) | Self::Contradicted(_) | Self::Replaced => None,
        }
    }
}

impl PendingSpend {
    pub fn spends(&self, nullifier: &Hex32) -> bool {
        self.nullifiers.contains(nullifier)
    }
}

pub fn minutes_until(expiry_ledger: u32, ledger: u32) -> u32 {
    let ledgers = expiry_ledger.saturating_sub(ledger).saturating_add(1);
    ledgers.saturating_mul(LEDGER_SECONDS).div_ceil(MINUTE_SECONDS)
}
