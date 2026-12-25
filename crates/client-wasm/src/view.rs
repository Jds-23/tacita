use api::encoding::{Amount, Hex32, HexBytes};
use api::pool::DepositCall;
use client::context::{PoolContext, StellarAddress};
use client::history::{self, HistoryKind, memo_to_text};
use client::pending::{self, Intent};
use client::request::{self, PreparedDeposit};
use client::wallet;
use serde::{Deserialize, Serialize};

use crate::Failure;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolConfig {
    network_id: Hex32,
    pool: String,
    verifier: String,
}

impl PoolConfig {
    pub fn context(&self) -> Result<PoolContext, Failure> {
        Ok(PoolContext {
            network: self.network_id.0,
            pool: StellarAddress::parse_contract(&self.pool)?,
            verifier: StellarAddress::parse_contract(&self.verifier)?,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terms {
    relayer: String,
    fee: Amount,
    expiry_ledger: u32,
    #[serde(default)]
    intent: Intent,
}

impl Terms {
    pub fn parse(&self) -> Result<request::Terms, Failure> {
        Ok(request::Terms {
            relayer: StellarAddress::parse(&self.relayer)?,
            fee: self.fee.0,
            expiry_ledger: self.expiry_ledger,
            intent: self.intent,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwapOrder {
    adapter: String,
    asset_out: u32,
    minimum_out: Amount,
    route: HexBytes,
}

impl SwapOrder {
    pub fn parse(self) -> Result<request::SwapOrder, Failure> {
        Ok(request::SwapOrder {
            adapter: StellarAddress::parse_contract(&self.adapter)?,
            asset_out: self.asset_out,
            minimum_out: self.minimum_out.0,
            route: self.route.0,
        })
    }
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SpendStatus {
    Confirmed {
        ledger: u32,
        transaction: Hex32,
        first_leaf: u32,
    },
    Contradicted {
        ledger: u32,
        transaction: Hex32,
        first_leaf: u32,
    },
    Unresolved {
        expiry_ledger: u32,
    },
    Expired,
    Replaced,
}

impl From<pending::SpendStatus> for SpendStatus {
    fn from(status: pending::SpendStatus) -> Self {
        match status {
            pending::SpendStatus::Confirmed(landing) => Self::Confirmed {
                ledger: landing.ledger,
                transaction: landing.transaction,
                first_leaf: landing.first_leaf,
            },
            pending::SpendStatus::Contradicted(landing) => Self::Contradicted {
                ledger: landing.ledger,
                transaction: landing.transaction,
                first_leaf: landing.first_leaf,
            },
            pending::SpendStatus::Unresolved { expiry_ledger } => Self::Unresolved { expiry_ledger },
            pending::SpendStatus::Expired => Self::Expired,
            pending::SpendStatus::Replaced => Self::Replaced,
        }
    }
}

#[derive(Serialize)]
pub struct Deposit {
    counter: u32,
    call: DepositCall,
}

impl From<PreparedDeposit> for Deposit {
    fn from(prepared: PreparedDeposit) -> Self {
        Self {
            counter: prepared.counter,
            call: prepared.call,
        }
    }
}

#[derive(Serialize)]
pub struct Balance {
    asset: u32,
    available: String,
    pending: String,
}

impl From<wallet::Balance> for Balance {
    fn from(balance: wallet::Balance) -> Self {
        Self {
            asset: balance.asset,
            available: balance.available.to_string(),
            pending: balance.pending.to_string(),
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Funding {
    Ready,
    Consolidate { transfers: usize },
    Insufficient { available: String },
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Kind {
    Deposited {
        asset: u32,
        amount: Amount,
    },
    Received {
        asset: u32,
        amount: Amount,
        memo: String,
    },
    Sent {
        asset: u32,
        amount: Amount,
        recipient_prefix: HexBytes,
    },
    Consolidated {
        asset: u32,
        amount: Amount,
    },
    Withdrawn {
        asset: u32,
        withdrawal: Amount,
        fee: Amount,
        recipient: String,
    },
    Swapped {
        asset_in: u32,
        asset_out: u32,
        withdrawal: Amount,
        fee: Amount,
        got: Amount,
    },
    Unresolved {
        asset: u32,
        spent: Amount,
    },
}

#[derive(Serialize)]
pub struct HistoryEntry {
    ledger: u32,
    transaction: Hex32,
    first_leaf: u32,
    #[serde(flatten)]
    kind: Kind,
}

impl From<&history::HistoryEntry> for HistoryEntry {
    fn from(entry: &history::HistoryEntry) -> Self {
        let kind = match entry.kind.clone() {
            HistoryKind::Deposited { asset, amount } => Kind::Deposited {
                asset,
                amount: Amount(amount),
            },
            HistoryKind::Received { asset, amount, memo } => Kind::Received {
                asset,
                amount: Amount(amount),
                memo: memo_to_text(&memo),
            },
            HistoryKind::Sent {
                asset,
                amount,
                recipient,
            } => Kind::Sent {
                asset,
                amount: Amount(amount),
                recipient_prefix: HexBytes(recipient.to_vec()),
            },
            HistoryKind::Consolidated { asset, amount } => Kind::Consolidated {
                asset,
                amount: Amount(amount),
            },
            HistoryKind::Withdrawn {
                asset,
                withdrawal,
                fee,
                recipient,
            } => Kind::Withdrawn {
                asset,
                withdrawal: Amount(withdrawal),
                fee: Amount(fee),
                recipient,
            },
            HistoryKind::Swapped {
                asset_in,
                asset_out,
                withdrawal,
                fee,
                got,
            } => Kind::Swapped {
                asset_in,
                asset_out,
                withdrawal: Amount(withdrawal),
                fee: Amount(fee),
                got: Amount(got),
            },
            HistoryKind::Unresolved { asset, spent } => Kind::Unresolved {
                asset,
                spent: Amount(spent),
            },
        };
        Self {
            ledger: entry.ledger,
            transaction: Hex32(entry.transaction),
            first_leaf: entry.first_leaf,
            kind,
        }
    }
}
