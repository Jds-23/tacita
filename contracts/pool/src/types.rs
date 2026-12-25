use soroban_sdk::{Address, Bytes, BytesN, Env, contractclient, contracttype};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Spend {
    pub proof: Bytes,
    pub root: BytesN<32>,
    pub nullifiers: (BytesN<32>, BytesN<32>),
    pub commitments: (BytesN<32>, BytesN<32>),
    pub withdrawal: u64,
    pub asset: u32,
    pub expiry_ledger: u32,
    pub relayer: Address,
    pub fee: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Order {
    pub adapter: Address,
    pub asset_out: u32,
    pub minimum_out: u64,
    pub inner_out: BytesN<32>,
    pub route: Bytes,
}

#[contractclient(name = "VerifierClient")]
pub trait Verifier {
    fn verify(env: Env, public_values: Bytes, proof: Bytes);
}

#[contractclient(name = "AdapterClient")]
pub trait Adapter {
    fn swap(
        env: Env,
        token_in: Address,
        token_out: Address,
        amount_in: u64,
        minimum_out: u64,
        route: Bytes,
        pool: Address,
    );
}
