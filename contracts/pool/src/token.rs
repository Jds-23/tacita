use soroban_sdk::{Address, Env, token::TokenClient};

use crate::error::PoolError;

pub fn balance(env: &Env, token: &Address) -> Result<i128, PoolError> {
    match TokenClient::new(env, token).try_balance(&env.current_contract_address()) {
        Ok(Ok(balance)) => Ok(balance),
        _ => Err(PoolError::TokenFailed),
    }
}

pub fn transfer(env: &Env, token: &Address, from: &Address, to: &Address, amount: u64) -> Result<(), PoolError> {
    match TokenClient::new(env, token).try_transfer(from, to, &i128::from(amount)) {
        Ok(Ok(())) => Ok(()),
        _ => Err(PoolError::TokenFailed),
    }
}

pub fn require_difference(larger: i128, smaller: i128, amount: u64) -> Result<(), PoolError> {
    if larger.checked_sub(smaller) != Some(i128::from(amount)) {
        return Err(PoolError::InexactTransfer);
    }
    Ok(())
}
