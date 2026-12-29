use core::time::Duration;

use spec::hash::Digest;
use spec::note::{DIGEST_BYTES, decode_digest};
use stellar_xdr::{
    ContractDataDurability, LedgerEntryData, LedgerKey, LedgerKeyContractData, ScAddress, ScMap, ScVal, ScVec,
};

use crate::rpc::{Entries, MAXIMUM_KEYS, Rpc, RpcError, Simulation};

pub const CHUNK_LEAVES: u32 = 64;
pub const CHUNKS_PER_READ: u32 = MAXIMUM_KEYS as u32 - 1;
pub(crate) const CATCH_UP_ATTEMPTS: usize = 20;
pub(crate) const CATCH_UP_DELAY: Duration = Duration::from_millis(1500);
const TREE_KEY: &str = "Tree";
const LEAVES_KEY: &str = "Leaves";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeState {
    pub ledger: u32,
    pub next_index: u32,
    pub root: [u8; DIGEST_BYTES],
}

pub struct LeafRange {
    pub tree: TreeState,
    pub leaves: Vec<Digest>,
}

fn storage_key(pool: &ScAddress, parts: Vec<ScVal>) -> Result<LedgerKey, RpcError> {
    let key = ScVec(parts.try_into().map_err(|_| RpcError::Malformed)?);
    Ok(LedgerKey::ContractData(LedgerKeyContractData {
        contract: pool.clone(),
        key: ScVal::Vec(Some(key)),
        durability: ContractDataDurability::Persistent,
    }))
}

fn symbol(text: &str) -> Result<ScVal, RpcError> {
    Ok(ScVal::Symbol(text.try_into().map_err(|_| RpcError::Malformed)?))
}

pub fn tree_key(pool: &ScAddress) -> Result<LedgerKey, RpcError> {
    storage_key(pool, vec![symbol(TREE_KEY)?])
}

pub fn leaves_key(pool: &ScAddress, chunk: u32) -> Result<LedgerKey, RpcError> {
    storage_key(pool, vec![symbol(LEAVES_KEY)?, ScVal::U32(chunk)])
}

pub fn field<'a>(map: &'a ScMap, name: &str) -> Option<&'a ScVal> {
    map.iter()
        .find(|entry| matches!(&entry.key, ScVal::Symbol(key) if key.as_slice() == name.as_bytes()))
        .map(|entry| &entry.val)
}

fn stored<'a>(entries: &'a Entries, key: &LedgerKey) -> Result<&'a ScVal, RpcError> {
    match entries.get(key) {
        Some(LedgerEntryData::ContractData(data)) => Ok(&data.val),
        _ => Err(RpcError::Malformed),
    }
}

fn digest_at(bytes: &[u8], position: usize) -> Option<&[u8; DIGEST_BYTES]> {
    bytes.get(position.checked_mul(DIGEST_BYTES)?..)?.first_chunk()
}

fn decode_tree(entries: &Entries, key: &LedgerKey) -> Result<TreeState, RpcError> {
    let ScVal::Map(Some(map)) = stored(entries, key)? else {
        return Err(RpcError::Malformed);
    };
    match (field(map, "next_index"), field(map, "root_slot"), field(map, "roots")) {
        (Some(ScVal::U32(next_index)), Some(ScVal::U32(slot)), Some(ScVal::Bytes(roots))) => Ok(TreeState {
            ledger: entries.ledger,
            next_index: *next_index,
            root: *digest_at(roots, *slot as usize).ok_or(RpcError::Malformed)?,
        }),
        _ => Err(RpcError::Malformed),
    }
}

pub async fn read_tree(rpc: &Rpc, pool: &ScAddress) -> Result<TreeState, RpcError> {
    let key = tree_key(pool)?;
    let entries = rpc.entries(core::slice::from_ref(&key)).await?;
    decode_tree(&entries, &key)
}

pub async fn simulate_with_tree(
    rpc: &Rpc,
    pool: &ScAddress,
    transaction: &str,
) -> Result<(Simulation, TreeState), RpcError> {
    let newest_seen = rpc.highest_ledger();
    for _ in 0..CATCH_UP_ATTEMPTS {
        let (simulation, tree) = simulate_on_one_server(rpc, pool, transaction).await?;
        if simulation.error.is_none() || tree.ledger >= newest_seen {
            return Ok((simulation, tree));
        }
        tokio::time::sleep(CATCH_UP_DELAY).await;
    }
    Err(RpcError::Behind)
}

async fn simulate_on_one_server(
    rpc: &Rpc,
    pool: &ScAddress,
    transaction: &str,
) -> Result<(Simulation, TreeState), RpcError> {
    let mut failure = RpcError::NoServer;
    for _ in 0..rpc.servers() {
        let server = rpc.pin().await?;
        match tokio::try_join!(server.simulate(transaction), read_tree(&server, pool)) {
            Err(error) if error.is_server_fault() => {
                server.reject(&error);
                failure = error;
            }
            answer => return answer,
        }
    }
    Err(failure)
}

pub async fn read_leaves(rpc: &Rpc, pool: &ScAddress, first_chunk: u32) -> Result<LeafRange, RpcError> {
    let tree = tree_key(pool)?;
    let mut leaves = Vec::new();
    let mut chunk = first_chunk;
    loop {
        let last = chunk.checked_add(CHUNKS_PER_READ).ok_or(RpcError::Malformed)?;
        let mut keys = vec![tree.clone()];
        for position in chunk..last {
            keys.push(leaves_key(pool, position)?);
        }
        let entries = rpc.entries(&keys).await?;
        let state = decode_tree(&entries, &tree)?;
        let filled = state.next_index.div_ceil(CHUNK_LEAVES);
        for position in chunk..last.min(filled) {
            let ScVal::Bytes(bytes) = stored(&entries, &leaves_key(pool, position)?)? else {
                return Err(RpcError::Malformed);
            };
            let count = (state.next_index - position * CHUNK_LEAVES).min(CHUNK_LEAVES);
            for offset in 0..count as usize {
                let encoded = digest_at(bytes, offset).ok_or(RpcError::Malformed)?;
                leaves.push(decode_digest(encoded).map_err(|_| RpcError::Malformed)?);
            }
        }
        if last >= filled {
            return Ok(LeafRange { tree: state, leaves });
        }
        chunk = last;
    }
}
