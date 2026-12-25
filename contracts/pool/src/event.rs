use soroban_sdk::{Address, Bytes, BytesN, contractevent};

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Deposit {
    #[topic]
    pub asset: u32,
    pub first_index: u32,
    pub commitment: BytesN<32>,
    pub inner: BytesN<32>,
    pub amount: u64,
    pub from: Address,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Transfer {
    pub first_index: u32,
    pub nullifiers: (BytesN<32>, BytesN<32>),
    pub commitments: (BytesN<32>, BytesN<32>),
    pub envelopes: (Bytes, Bytes),
    pub relayer: Address,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Withdraw {
    #[topic]
    pub asset: u32,
    pub first_index: u32,
    pub nullifiers: (BytesN<32>, BytesN<32>),
    pub commitments: (BytesN<32>, BytesN<32>),
    pub withdrawal: u64,
    pub fee: u64,
    pub recipient: Address,
    pub relayer: Address,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Swap {
    #[topic]
    pub asset_in: u32,
    #[topic]
    pub asset_out: u32,
    pub first_index: u32,
    pub nullifiers: (BytesN<32>, BytesN<32>),
    pub commitments: (BytesN<32>, BytesN<32>, BytesN<32>),
    pub inner_out: BytesN<32>,
    pub withdrawal: u64,
    pub fee: u64,
    pub got: u64,
    pub adapter: Address,
    pub relayer: Address,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssetListed {
    #[topic]
    pub asset: u32,
    pub token: Address,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdapterSet {
    #[topic]
    pub adapter: Address,
    pub is_allowed: bool,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DepositsPaused {
    pub is_paused: bool,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SwapsPaused {
    pub is_paused: bool,
}
