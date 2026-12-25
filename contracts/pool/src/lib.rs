#![no_std]

mod error;
mod event;
mod spend;
mod storage;
mod token;
mod tree;
mod types;

pub use error::PoolError;
pub use event::{AdapterSet, AssetListed, Deposit, DepositsPaused, Swap, SwapsPaused, Transfer, Withdraw};
pub use storage::Key;
pub use tree::{CHUNK_LEAVES, ROOT_HISTORY, Tree};
pub use types::{Adapter, Order, Spend, Verifier};

use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::KoalaBear;
use soroban_sdk::{Address, Bytes, BytesN, Env, contract, contractimpl};
use spec::binding::{Operation, swap_body, transfer_body};
use spec::note::{commitment, encode_digest};

use crate::spend::{address_text, authorize, digest, keccak};
use crate::types::AdapterClient;

pub const ENVELOPE_BYTES: u32 = 1217;

#[contract]
pub struct Pool;

#[contractimpl]
impl Pool {
    pub fn __constructor(env: Env, admin: Address, verifier: Address) {
        storage::initialize(&env, &admin, &verifier);
        tree::initialize(&env);
    }

    pub fn deposit(env: Env, from: Address, asset: u32, amount: u64, inner: BytesN<32>) -> Result<u32, PoolError> {
        from.require_auth();
        if storage::deposits_paused(&env) {
            return Err(PoolError::DepositsPaused);
        }
        if amount == 0 {
            return Err(PoolError::ZeroAmount);
        }
        let token = storage::asset(&env, asset)?;
        let leaf = commitment(&digest(&inner)?, amount, KoalaBear::from_u32(asset));
        let first_index = tree::insert(&env, &[leaf], None)?;
        storage::credit(&env, asset, amount)?;
        storage::renew_instance(&env);

        let before = token::balance(&env, &token)?;
        token::transfer(&env, &token, &from, &env.current_contract_address(), amount)?;
        token::require_difference(token::balance(&env, &token)?, before, amount)?;

        Deposit {
            asset,
            first_index,
            commitment: BytesN::from_array(&env, &encode_digest(&leaf)),
            inner,
            amount,
            from,
        }
        .publish(&env);
        Ok(first_index)
    }

    pub fn transfer(env: Env, spend: Spend, envelopes: (Bytes, Bytes)) -> Result<u32, PoolError> {
        spend::require_private(&spend)?;
        if envelopes.0.len() != ENVELOPE_BYTES || envelopes.1.len() != ENVELOPE_BYTES {
            return Err(PoolError::EnvelopeLength);
        }
        let body = transfer_body(&[keccak(&env, &envelopes.0), keccak(&env, &envelopes.1)]);
        let outputs = authorize(&env, &spend, Operation::Transfer, &body)?;
        let first_index = tree::insert(&env, &outputs, None)?;
        storage::renew_instance(&env);
        Transfer {
            first_index,
            nullifiers: spend.nullifiers,
            commitments: spend.commitments,
            envelopes,
            relayer: spend.relayer,
        }
        .publish(&env);
        Ok(first_index)
    }

    pub fn withdraw(env: Env, spend: Spend, recipient: Address) -> Result<u32, PoolError> {
        spend::require_public_amount(&spend)?;
        let pool = env.current_contract_address();
        if recipient == pool {
            return Err(PoolError::RecipientIsPool);
        }
        let token = storage::asset(&env, spend.asset)?;
        let outputs = authorize(&env, &spend, Operation::Withdraw, &address_text(&recipient)?)?;
        storage::debit(&env, spend.asset, spend.withdrawal)?;
        let first_index = tree::insert(&env, &outputs, None)?;
        storage::renew_instance(&env);

        let before = token::balance(&env, &token)?;
        token::transfer(&env, &token, &pool, &recipient, spend.withdrawal - spend.fee)?;
        if spend.fee > 0 {
            token::transfer(&env, &token, &pool, &spend.relayer, spend.fee)?;
        }
        token::require_difference(before, token::balance(&env, &token)?, spend.withdrawal)?;

        Withdraw {
            asset: spend.asset,
            first_index,
            nullifiers: spend.nullifiers,
            commitments: spend.commitments,
            withdrawal: spend.withdrawal,
            fee: spend.fee,
            recipient,
            relayer: spend.relayer,
        }
        .publish(&env);
        Ok(first_index)
    }

    pub fn swap(env: Env, spend: Spend, order: Order) -> Result<u64, PoolError> {
        if storage::swaps_paused(&env) {
            return Err(PoolError::SwapsPaused);
        }
        spend::require_public_amount(&spend)?;
        if order.minimum_out == 0 {
            return Err(PoolError::ZeroMinimum);
        }
        if order.asset_out == spend.asset {
            return Err(PoolError::SameAsset);
        }
        storage::require_adapter(&env, &order.adapter)?;
        let token_in = storage::asset(&env, spend.asset)?;
        let token_out = storage::asset(&env, order.asset_out)?;
        let inner_out = digest(&order.inner_out)?;
        let body = swap_body(
            &address_text(&order.adapter)?,
            order.asset_out,
            order.minimum_out,
            &order.inner_out.to_array(),
            &keccak(&env, &order.route),
        );
        let outputs = authorize(&env, &spend, Operation::Swap, &body)?;
        storage::debit(&env, spend.asset, spend.withdrawal)?;

        let got = trade(&env, &spend, &order, &token_in, &token_out)?;
        storage::credit(&env, order.asset_out, got)?;
        let bought = commitment(&inner_out, got, KoalaBear::from_u32(order.asset_out));
        let first_index = tree::insert(&env, &outputs, Some(bought))?;
        storage::renew_instance(&env);

        Swap {
            asset_in: spend.asset,
            asset_out: order.asset_out,
            first_index,
            nullifiers: spend.nullifiers,
            commitments: (
                spend.commitments.0,
                spend.commitments.1,
                BytesN::from_array(&env, &encode_digest(&bought)),
            ),
            inner_out: order.inner_out,
            withdrawal: spend.withdrawal,
            fee: spend.fee,
            got,
            adapter: order.adapter,
            relayer: spend.relayer,
        }
        .publish(&env);
        Ok(got)
    }

    pub fn list_asset(env: Env, token: Address) -> Result<u32, PoolError> {
        storage::authorize_admin(&env);
        if token == env.current_contract_address() {
            return Err(PoolError::InvalidToken);
        }
        token::balance(&env, &token)?;
        let asset = storage::list_asset(&env, &token)?;
        AssetListed { asset, token }.publish(&env);
        Ok(asset)
    }

    pub fn set_adapter(env: Env, adapter: Address, is_allowed: bool) {
        storage::authorize_admin(&env);
        storage::set_adapter(&env, &adapter, is_allowed);
        AdapterSet { adapter, is_allowed }.publish(&env);
    }

    pub fn set_deposits_paused(env: Env, is_paused: bool) {
        storage::authorize_admin(&env);
        storage::set_paused(&env, &Key::DepositsPaused, is_paused);
        DepositsPaused { is_paused }.publish(&env);
    }

    pub fn set_swaps_paused(env: Env, is_paused: bool) {
        storage::authorize_admin(&env);
        storage::set_paused(&env, &Key::SwapsPaused, is_paused);
        SwapsPaused { is_paused }.publish(&env);
    }

    pub fn root(env: Env) -> BytesN<32> {
        tree::load(&env).root(&env)
    }

    pub fn is_known_root(env: Env, root: BytesN<32>) -> bool {
        tree::load(&env).is_known_root(&root)
    }

    pub fn next_index(env: Env) -> u32 {
        tree::load(&env).next_index
    }

    pub fn is_spent(env: Env, nullifier: BytesN<32>) -> bool {
        storage::is_spent(&env, &nullifier)
    }

    pub fn leaves(env: Env, chunk: u32) -> Bytes {
        tree::leaves(&env, chunk)
    }

    pub fn asset(env: Env, id: u32) -> Result<Address, PoolError> {
        storage::asset(&env, id)
    }

    pub fn asset_count(env: Env) -> u32 {
        storage::asset_count(&env)
    }

    pub fn held(env: Env, id: u32) -> Result<i128, PoolError> {
        storage::held(&env, id)
    }

    pub fn verifier(env: Env) -> Address {
        storage::verifier(&env)
    }
}

fn trade(env: &Env, spend: &Spend, order: &Order, token_in: &Address, token_out: &Address) -> Result<u64, PoolError> {
    let pool = env.current_contract_address();
    let sold = spend.withdrawal - spend.fee;
    let before_in = token::balance(env, token_in)?;
    let before_out = token::balance(env, token_out)?;
    if spend.fee > 0 {
        token::transfer(env, token_in, &pool, &spend.relayer, spend.fee)?;
    }
    token::transfer(env, token_in, &pool, &order.adapter, sold)?;
    let adapter = AdapterClient::new(env, &order.adapter);
    match adapter.try_swap(token_in, token_out, &sold, &order.minimum_out, &order.route, &pool) {
        Ok(Ok(())) => {}
        _ => return Err(PoolError::AdapterFailed),
    }
    token::require_difference(before_in, token::balance(env, token_in)?, spend.withdrawal)?;
    let rise = token::balance(env, token_out)?
        .checked_sub(before_out)
        .ok_or(PoolError::BalanceOverflow)?;
    if rise < i128::from(order.minimum_out) {
        return Err(PoolError::OutputBelowMinimum);
    }
    u64::try_from(rise).map_err(|_| PoolError::OutputTooLarge)
}
