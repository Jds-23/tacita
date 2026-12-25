#![no_std]

use soroban_sdk::{
    Address, Bytes, Env, Error, IntoVal, InvokeError, Symbol, Val, Vec, contract, contracterror, contractimpl,
    contracttype, panic_with_error, token::TokenClient, vec,
};

pub const RATE: i128 = 2;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum HostileError {
    InsufficientBalance = 1,
    Trapped = 2,
    InsufficientOutput = 3,
}

#[contracttype]
#[derive(Clone)]
pub struct Attack {
    pub pool: Address,
    pub function: Symbol,
    pub arguments: Vec<Val>,
}

#[contracttype]
#[derive(Clone)]
pub enum TokenBehaviour {
    Honest,
    FeeOnTransfer,
    Generous,
    NoMovement,
    Reenter(Attack),
}

#[contracttype]
#[derive(Clone)]
pub enum AdapterBehaviour {
    Deliver(i128),
    KeepEverything,
    ReturnInput(i128, i128),
    PullFromPool,
    Reenter(Attack, i128),
    ClaimOutput(u64),
    Trap,
}

#[contracttype]
enum Key {
    Token,
    Adapter,
    Balance(Address),
    ReentryAttempted,
    ReentrySucceeded,
    Pair,
    Withheld,
}

#[contract]
pub struct Hostile;

fn shift(env: &Env, holder: &Address, change: i128) {
    let key = Key::Balance(holder.clone());
    let balance: i128 = env.storage().persistent().get(&key).unwrap_or(0);
    if balance + change < 0 {
        panic_with_error!(env, HostileError::InsufficientBalance);
    }
    env.storage().persistent().set(&key, &(balance + change));
}

fn reenter(env: &Env, attack: Attack) {
    let instance = env.storage().instance();
    instance.set(&Key::ReentryAttempted, &true);
    let result: Result<Result<Val, _>, Result<Error, InvokeError>> =
        env.try_invoke_contract(&attack.pool, &attack.function, attack.arguments);
    if result.is_ok() {
        instance.set(&Key::ReentrySucceeded, &true);
    }
}

fn pair(env: &Env) -> Address {
    env.storage().instance().get(&Key::Pair).expect("pair is configured")
}

#[contractimpl]
impl Hostile {
    pub fn configure_token(env: Env, behaviour: TokenBehaviour) {
        env.storage().instance().set(&Key::Token, &behaviour);
    }

    pub fn configure_adapter(env: Env, behaviour: AdapterBehaviour) {
        env.storage().instance().set(&Key::Adapter, &behaviour);
    }

    pub fn configure_router(env: Env, pair: Address, withheld: i128) {
        env.storage().instance().set(&Key::Pair, &pair);
        env.storage().instance().set(&Key::Withheld, &withheld);
    }

    pub fn reentry(env: Env) -> (bool, bool) {
        let instance = env.storage().instance();
        (
            instance.get(&Key::ReentryAttempted).unwrap_or(false),
            instance.get(&Key::ReentrySucceeded).unwrap_or(false),
        )
    }

    pub fn mint(env: Env, to: Address, amount: i128) {
        shift(&env, &to, amount);
    }

    pub fn balance(env: Env, id: Address) -> i128 {
        env.storage().persistent().get(&Key::Balance(id)).unwrap_or(0)
    }

    pub fn transfer(env: Env, from: Address, to: Address, amount: i128) {
        from.require_auth();
        let behaviour = env
            .storage()
            .instance()
            .get(&Key::Token)
            .unwrap_or(TokenBehaviour::Honest);
        let received = match behaviour {
            TokenBehaviour::Honest => amount,
            TokenBehaviour::FeeOnTransfer => amount - 1,
            TokenBehaviour::Generous => amount + 1,
            TokenBehaviour::NoMovement => return,
            TokenBehaviour::Reenter(attack) => {
                reenter(&env, attack);
                amount
            }
        };
        shift(&env, &from, -amount);
        shift(&env, &to, received);
    }

    pub fn swap(
        env: Env,
        token_in: Address,
        token_out: Address,
        _amount_in: u64,
        _minimum_out: u64,
        _route: Bytes,
        pool: Address,
    ) -> Val {
        let own = env.current_contract_address();
        let sold = TokenClient::new(&env, &token_in);
        let bought = TokenClient::new(&env, &token_out);
        let behaviour = env
            .storage()
            .instance()
            .get(&Key::Adapter)
            .unwrap_or(AdapterBehaviour::KeepEverything);
        match behaviour {
            AdapterBehaviour::Deliver(amount) => bought.transfer(&own, &pool, &amount),
            AdapterBehaviour::KeepEverything => {}
            AdapterBehaviour::ReturnInput(input, output) => {
                sold.transfer(&own, &pool, &input);
                bought.transfer(&own, &pool, &output);
            }
            AdapterBehaviour::PullFromPool => sold.transfer(&pool, &own, &1),
            AdapterBehaviour::Reenter(attack, amount) => {
                reenter(&env, attack);
                bought.transfer(&own, &pool, &amount);
            }
            AdapterBehaviour::ClaimOutput(amount) => return amount.into_val(&env),
            AdapterBehaviour::Trap => panic_with_error!(&env, HostileError::Trapped),
        }
        ().into_val(&env)
    }

    pub fn pay(env: Env, token: Address, to: Address, amount: i128) {
        TokenClient::new(&env, &token).transfer(&env.current_contract_address(), &to, &amount);
    }

    pub fn router_pair_for(env: Env, _token_a: Address, _token_b: Address) -> Address {
        pair(&env)
    }

    pub fn swap_exact_tokens_for_tokens(
        env: Env,
        amount_in: i128,
        amount_out_min: i128,
        path: Vec<Address>,
        to: Address,
        _deadline: u64,
    ) -> Vec<i128> {
        to.require_auth();
        let pair = pair(&env);
        let withheld: i128 = env.storage().instance().get(&Key::Withheld).unwrap_or(0);
        let amount_out = amount_in * RATE - withheld;
        if withheld == 0 && amount_out < amount_out_min {
            panic_with_error!(&env, HostileError::InsufficientOutput);
        }
        let token_in = path.first().expect("path has a first token");
        let token_out = path.last().expect("path has a last token");
        TokenClient::new(&env, &token_in).transfer(&to, &pair, &amount_in);
        HostileClient::new(&env, &pair).pay(&token_out, &to, &amount_out);
        vec![&env, amount_in, amount_out]
    }
}
