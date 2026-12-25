#![no_std]

use soroban_sdk::address_payload::AddressPayload;
use soroban_sdk::auth::{ContractContext, InvokerContractAuthEntry, SubContractInvocation};
use soroban_sdk::{
    Address, Bytes, BytesN, Env, IntoVal, Vec, contract, contractclient, contracterror, contractimpl, contracttype,
    symbol_short, token::TokenClient, vec,
};

pub const HOP_BYTES: u32 = 32;
pub const MINIMUM_PATH: u32 = 2;
pub const MAXIMUM_PATH: u32 = 4;
const NO_DEADLINE: u64 = u64::MAX;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum AdapterError {
    RouteLength = 1,
    RouteEnds = 2,
    RouterFailed = 3,
    FundsRetained = 4,
}

#[contracttype]
enum Key {
    Router,
}

#[contractclient(name = "RouterClient")]
pub trait Router {
    fn router_pair_for(env: Env, token_a: Address, token_b: Address) -> Address;
    fn swap_exact_tokens_for_tokens(
        env: Env,
        amount_in: i128,
        amount_out_min: i128,
        path: Vec<Address>,
        to: Address,
        deadline: u64,
    ) -> Vec<i128>;
}

#[contract]
pub struct Adapter;

fn router_address(env: &Env) -> Address {
    env.storage()
        .instance()
        .get(&Key::Router)
        .expect("constructor sets the router")
}

fn decode_route(env: &Env, route: &Bytes) -> Result<Vec<Address>, AdapterError> {
    let hops = route.len() / HOP_BYTES;
    if !route.len().is_multiple_of(HOP_BYTES) || !(MINIMUM_PATH..=MAXIMUM_PATH).contains(&hops) {
        return Err(AdapterError::RouteLength);
    }
    let mut path = Vec::new(env);
    for hop in 0..hops {
        let start = hop * HOP_BYTES;
        let identifier: BytesN<32> = route
            .slice(start..start + HOP_BYTES)
            .try_into()
            .map_err(|_| AdapterError::RouteLength)?;
        path.push_back(Address::from_payload(env, AddressPayload::ContractIdHash(identifier)));
    }
    Ok(path)
}

fn authorize_transfer(env: &Env, token: &Address, to: &Address, amount: i128) {
    let context = ContractContext {
        contract: token.clone(),
        fn_name: symbol_short!("transfer"),
        args: (env.current_contract_address(), to.clone(), amount).into_val(env),
    };
    env.authorize_as_current_contract(vec![
        env,
        InvokerContractAuthEntry::Contract(SubContractInvocation {
            context,
            sub_invocations: vec![env],
        }),
    ]);
}

#[contractimpl]
impl Adapter {
    pub fn __constructor(env: Env, router: Address) {
        env.storage().instance().set(&Key::Router, &router);
    }

    pub fn router(env: Env) -> Address {
        router_address(&env)
    }

    pub fn swap(
        env: Env,
        token_in: Address,
        token_out: Address,
        amount_in: u64,
        minimum_out: u64,
        route: Bytes,
        pool: Address,
    ) -> Result<(), AdapterError> {
        let path = decode_route(&env, &route)?;
        if path.first().as_ref() != Some(&token_in) || path.last().as_ref() != Some(&token_out) {
            return Err(AdapterError::RouteEnds);
        }
        let next = path.get(1).ok_or(AdapterError::RouteLength)?;
        let router = RouterClient::new(&env, &router_address(&env));
        let pair = match router.try_router_pair_for(&token_in, &next) {
            Ok(Ok(pair)) => pair,
            _ => return Err(AdapterError::RouterFailed),
        };
        let amount = i128::from(amount_in);
        let adapter = env.current_contract_address();
        let sold = TokenClient::new(&env, &token_in);
        let bought = TokenClient::new(&env, &token_out);
        let sold_before = sold.balance(&adapter);
        let bought_before = bought.balance(&adapter);
        authorize_transfer(&env, &token_in, &pair, amount);
        match router.try_swap_exact_tokens_for_tokens(&amount, &i128::from(minimum_out), &path, &adapter, &NO_DEADLINE)
        {
            Ok(Ok(_)) => {}
            _ => return Err(AdapterError::RouterFailed),
        }
        let received = bought
            .balance(&adapter)
            .checked_sub(bought_before)
            .ok_or(AdapterError::FundsRetained)?;
        bought.transfer(&adapter, &pool, &received);
        if sold_before.checked_sub(sold.balance(&adapter)) != Some(amount) || bought.balance(&adapter) != bought_before
        {
            return Err(AdapterError::FundsRetained);
        }
        Ok(())
    }
}
