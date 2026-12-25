use serde::{Deserialize, Serialize};

use crate::encoding::{Amount, Hex32, HexBytes};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spend {
    pub proof: HexBytes,
    pub root: Hex32,
    pub nullifiers: [Hex32; 2],
    pub commitments: [Hex32; 2],
    pub withdrawal: Amount,
    pub asset: u32,
    pub expiry_ledger: u32,
    pub relayer: String,
    pub fee: Amount,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub adapter: String,
    pub asset_out: u32,
    pub minimum_out: Amount,
    pub inner_out: Hex32,
    pub route: HexBytes,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum SpendCall {
    Transfer { spend: Spend, envelopes: [HexBytes; 2] },
    Withdraw { spend: Spend, recipient: String },
    Swap { spend: Spend, order: Order },
}

impl SpendCall {
    pub fn spend(&self) -> &Spend {
        match self {
            Self::Transfer { spend, .. } | Self::Withdraw { spend, .. } | Self::Swap { spend, .. } => spend,
        }
    }

    pub fn spend_mut(&mut self) -> &mut Spend {
        match self {
            Self::Transfer { spend, .. } | Self::Withdraw { spend, .. } | Self::Swap { spend, .. } => spend,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DepositCall {
    pub asset: u32,
    pub amount: Amount,
    pub inner: Hex32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum EventBody {
    Deposit {
        asset: u32,
        amount: Amount,
        inner: Hex32,
        commitment: Hex32,
    },
    Transfer {
        nullifiers: [Hex32; 2],
        commitments: [Hex32; 2],
        envelopes: [HexBytes; 2],
    },
    Withdraw {
        nullifiers: [Hex32; 2],
        commitments: [Hex32; 2],
        asset: u32,
        withdrawal: Amount,
        fee: Amount,
        recipient: String,
    },
    Swap {
        nullifiers: [Hex32; 2],
        commitments: [Hex32; 3],
        asset_in: u32,
        asset_out: u32,
        withdrawal: Amount,
        fee: Amount,
        got: Amount,
        inner_out: Hex32,
    },
}

impl EventBody {
    pub fn commitments(&self) -> &[Hex32] {
        match self {
            Self::Deposit { commitment, .. } => core::slice::from_ref(commitment),
            Self::Transfer { commitments, .. } | Self::Withdraw { commitments, .. } => commitments,
            Self::Swap { commitments, .. } => commitments,
        }
    }

    pub fn spend(&self) -> Option<(&[Hex32; 2], [Hex32; 2])> {
        match self {
            Self::Deposit { .. } => None,
            Self::Transfer {
                nullifiers,
                commitments,
                ..
            }
            | Self::Withdraw {
                nullifiers,
                commitments,
                ..
            } => Some((nullifiers, *commitments)),
            Self::Swap {
                nullifiers,
                commitments: [first, second, _],
                ..
            } => Some((nullifiers, [*first, *second])),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolEvent {
    pub first_leaf: u32,
    pub ledger: u32,
    pub transaction: Hex32,
    #[serde(flatten)]
    pub body: EventBody,
}
