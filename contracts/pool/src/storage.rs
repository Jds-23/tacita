use p3_field::PrimeField32;
use p3_koala_bear::KoalaBear;
use soroban_sdk::{Address, BytesN, Env, IntoVal, TryFromVal, Val, contracttype};
use spec::note::PRIVATE_ASSET;

use crate::error::PoolError;

const LEDGERS_PER_DAY: u32 = 17_280;
const RENEWAL_THRESHOLD: u32 = 90 * LEDGERS_PER_DAY;
const RENEWAL_TARGET: u32 = 120 * LEDGERS_PER_DAY;

#[contracttype]
pub enum Key {
    Admin,
    Verifier,
    AssetCount,
    DepositsPaused,
    SwapsPaused,
    Tree,
    Leaves(u32),
    Nullifier(BytesN<32>),
    Commitment(BytesN<32>),
    Asset(u32),
    AssetOf(Address),
    Held(u32),
    Adapter(Address),
}

pub fn renew(env: &Env, key: &Key) {
    env.storage()
        .persistent()
        .extend_ttl(key, RENEWAL_THRESHOLD, RENEWAL_TARGET);
}

pub fn renew_instance(env: &Env) {
    env.storage().instance().extend_ttl(RENEWAL_THRESHOLD, RENEWAL_TARGET);
}

pub fn write<V: IntoVal<Env, Val>>(env: &Env, key: &Key, value: &V) {
    env.storage().persistent().set(key, value);
    renew(env, key);
}

pub fn read<V: TryFromVal<Env, Val>>(env: &Env, key: &Key) -> Option<V> {
    env.storage().persistent().get(key)
}

pub fn exists(env: &Env, key: &Key) -> bool {
    env.storage().persistent().has(key)
}

pub fn initialize(env: &Env, admin: &Address, verifier: &Address) {
    let instance = env.storage().instance();
    instance.set(&Key::Admin, admin);
    instance.set(&Key::Verifier, verifier);
    instance.set(&Key::AssetCount, &0u32);
    instance.set(&Key::DepositsPaused, &false);
    instance.set(&Key::SwapsPaused, &false);
    renew_instance(env);
}

fn configured<V: TryFromVal<Env, Val>>(env: &Env, key: &Key) -> V {
    env.storage().instance().get(key).expect("constructor sets every field")
}

pub fn authorize_admin(env: &Env) {
    configured::<Address>(env, &Key::Admin).require_auth();
}

pub fn verifier(env: &Env) -> Address {
    configured(env, &Key::Verifier)
}

pub fn asset_count(env: &Env) -> u32 {
    configured(env, &Key::AssetCount)
}

pub fn deposits_paused(env: &Env) -> bool {
    configured(env, &Key::DepositsPaused)
}

pub fn swaps_paused(env: &Env) -> bool {
    configured(env, &Key::SwapsPaused)
}

pub fn set_paused(env: &Env, key: &Key, is_paused: bool) {
    env.storage().instance().set(key, &is_paused);
    renew_instance(env);
}

pub fn list_asset(env: &Env, token: &Address) -> Result<u32, PoolError> {
    let listing = Key::AssetOf(token.clone());
    if exists(env, &listing) {
        return Err(PoolError::AssetAlreadyListed);
    }
    let asset = asset_count(env).checked_add(1).ok_or(PoolError::AssetLimit)?;
    if asset >= KoalaBear::ORDER_U32 {
        return Err(PoolError::AssetLimit);
    }
    assert!(asset != PRIVATE_ASSET);
    write(env, &listing, &asset);
    write(env, &Key::Asset(asset), token);
    write(env, &Key::Held(asset), &0i128);
    env.storage().instance().set(&Key::AssetCount, &asset);
    renew_instance(env);
    Ok(asset)
}

pub fn asset(env: &Env, id: u32) -> Result<Address, PoolError> {
    read(env, &Key::Asset(id)).ok_or(PoolError::UnknownAsset)
}

pub fn held(env: &Env, asset: u32) -> Result<i128, PoolError> {
    read(env, &Key::Held(asset)).ok_or(PoolError::UnknownAsset)
}

pub fn credit(env: &Env, asset: u32, amount: u64) -> Result<(), PoolError> {
    let total = held(env, asset)?
        .checked_add(i128::from(amount))
        .ok_or(PoolError::BalanceOverflow)?;
    write(env, &Key::Held(asset), &total);
    renew(env, &Key::Asset(asset));
    Ok(())
}

pub fn debit(env: &Env, asset: u32, amount: u64) -> Result<(), PoolError> {
    let amount = i128::from(amount);
    let total = held(env, asset)?;
    if total < amount {
        return Err(PoolError::HeldExceeded);
    }
    write(env, &Key::Held(asset), &(total - amount));
    renew(env, &Key::Asset(asset));
    Ok(())
}

pub fn set_adapter(env: &Env, adapter: &Address, is_allowed: bool) {
    let key = Key::Adapter(adapter.clone());
    if is_allowed {
        write(env, &key, &true);
    } else {
        env.storage().persistent().remove(&key);
    }
    renew_instance(env);
}

pub fn require_adapter(env: &Env, adapter: &Address) -> Result<(), PoolError> {
    let key = Key::Adapter(adapter.clone());
    if !exists(env, &key) {
        return Err(PoolError::AdapterNotAllowed);
    }
    renew(env, &key);
    Ok(())
}

pub fn is_spent(env: &Env, nullifier: &BytesN<32>) -> bool {
    exists(env, &Key::Nullifier(nullifier.clone()))
}

pub fn spend_nullifier(env: &Env, nullifier: &BytesN<32>) -> Result<(), PoolError> {
    let key = Key::Nullifier(nullifier.clone());
    if exists(env, &key) {
        return Err(PoolError::NullifierSpent);
    }
    write(env, &key, &());
    Ok(())
}

pub fn record_commitment(env: &Env, commitment: &BytesN<32>, index: u32) -> Result<(), PoolError> {
    let key = Key::Commitment(commitment.clone());
    if exists(env, &key) {
        return Err(PoolError::DuplicateCommitment);
    }
    write(env, &key, &index);
    Ok(())
}
