use hostile::{AdapterBehaviour, Attack, HostileClient, TokenBehaviour};
use pool::{Order, PoolError, Spend};
use soroban_sdk::{Address, Bytes, IntoVal, Symbol};

use crate::world::*;

const FUNDS: u64 = 1_000_000;
const WITHDRAWAL: u64 = 10_000;
const FEE: u64 = 100;
const SOLD: i128 = (WITHDRAWAL - FEE) as i128;
const MINIMUM: u64 = 5_000;
const STUB_PROOF_BYTES: u32 = 32;
const REENTRIES: [&str; 4] = ["deposit", "transfer", "withdraw", "swap"];

fn funded(artifacts: &Artifacts) -> World {
    let world = World::new(artifacts);
    for asset in [ASSET_A, ASSET_B, ASSET_HOSTILE] {
        world.fund(asset, FUNDS);
    }
    world.advance(1);
    world
}

fn attack(world: &World, function: &str, attacker: &Address) -> (Attack, Spend) {
    let env = &world.env;
    let action = match function {
        "swap" => Action::Swap(world.order(&world.adapter, ASSET_A, ASSET_B, MINIMUM)),
        "withdraw" => Action::Withdraw(attacker.clone()),
        _ => world.transfer_action(),
    };
    let (withdrawal, asset) = match action {
        Action::Transfer(_) => (0, 0),
        _ => (WITHDRAWAL, ASSET_A),
    };
    let mut spend = world.unsigned(withdrawal, asset, 0);
    spend.relayer = attacker.clone();
    world.prove(&mut spend, &action);
    spend.proof = spend.proof.slice(..STUB_PROOF_BYTES);
    let arguments = match &action {
        _ if function == "deposit" => (attacker, ASSET_A, 1u64, world.random_bytes()).into_val(env),
        Action::Transfer(envelopes) => (&spend, envelopes).into_val(env),
        Action::Withdraw(recipient) => (&spend, recipient).into_val(env),
        Action::Swap(order) => (&spend, order).into_val(env),
    };
    let attack = Attack {
        pool: world.pool.clone(),
        function: Symbol::new(env, function),
        arguments,
    };
    (attack, spend)
}

pub fn hostile_adapters(artifacts: &Artifacts) {
    let world = funded(artifacts);
    let client = HostileClient::new(&world.env, &world.hostile_adapter);
    let too_large = i128::from(u64::MAX) + 1;
    let action = Action::Swap(world.order(&world.hostile_adapter, ASSET_A, ASSET_B, MINIMUM));
    let spend = world.proven(WITHDRAWAL, ASSET_A, FEE, &action);
    for (name, behaviour, expected) in [
        (
            "adapter keeps everything",
            AdapterBehaviour::KeepEverything,
            PoolError::OutputBelowMinimum,
        ),
        (
            "adapter delivers one below the minimum",
            AdapterBehaviour::Deliver(i128::from(MINIMUM) - 1),
            PoolError::OutputBelowMinimum,
        ),
        (
            "adapter returns part of the input",
            AdapterBehaviour::ReturnInput(1, i128::from(MINIMUM)),
            PoolError::InexactTransfer,
        ),
        (
            "adapter returns the whole input",
            AdapterBehaviour::ReturnInput(SOLD, i128::from(MINIMUM)),
            PoolError::InexactTransfer,
        ),
        (
            "output of 2^64",
            AdapterBehaviour::Deliver(too_large),
            PoolError::OutputTooLarge,
        ),
        (
            "adapter pulls from the pool",
            AdapterBehaviour::PullFromPool,
            PoolError::AdapterFailed,
        ),
        ("adapter traps", AdapterBehaviour::Trap, PoolError::AdapterFailed),
    ] {
        client.configure_adapter(&behaviour);
        world.rejects_fresh(name, expected, &spend, &action);
    }
    for function in REENTRIES {
        let (attack, nested) = attack(&world, function, &world.hostile_adapter);
        client.configure_adapter(&AdapterBehaviour::Reenter(attack.clone(), 0));
        world.rejects_fresh(
            "failed swap with re-entry",
            PoolError::OutputBelowMinimum,
            &spend,
            &action,
        );
        client.configure_adapter(&AdapterBehaviour::Reenter(attack.clone(), i128::from(MINIMUM)));
        let action = Action::Swap(world.order(&world.hostile_adapter, ASSET_A, ASSET_B, MINIMUM));
        let spend = world.proven(WITHDRAWAL, ASSET_A, FEE, &action);
        assert_eq!(
            world.accepts("swap around a refused re-entry", &spend, &action),
            MINIMUM
        );
        assert_eq!(client.reentry(), (true, false));
        assert!(!world.client().is_spent(&nested.nullifiers.0));
        println!("reject re-entry into {function} from an adapter: host refused");
    }
    client.configure_adapter(&AdapterBehaviour::Deliver(i128::from(u64::MAX)));
    let largest = world.accepts("swap with the largest output", &spend, &action);
    assert_eq!(largest, u64::MAX);
}

pub fn hostile_tokens(artifacts: &Artifacts) {
    let world = funded(artifacts);
    let token = HostileClient::new(&world.env, &world.tokens[ASSET_HOSTILE as usize - 1]);
    let action = world.withdraw_action();
    let spend = world.proven(WITHDRAWAL, ASSET_HOSTILE, FEE, &action);
    for behaviour in [
        TokenBehaviour::FeeOnTransfer,
        TokenBehaviour::Generous,
        TokenBehaviour::NoMovement,
    ] {
        token.configure_token(&behaviour);
        let before = world.fingerprint();
        assert_eq!(
            world.deposit(ASSET_HOSTILE, 50, &world.random_bytes()),
            Err(PoolError::InexactTransfer)
        );
        assert_eq!(world.fingerprint(), before);
    }
    println!("reject deposit of a token that moves a wrong amount: 3 behaviours");
    world.rejects_fresh(
        "withdrawal of a token that does not move",
        PoolError::InexactTransfer,
        &spend,
        &action,
    );
    for function in REENTRIES {
        let (attack, nested) = attack(&world, function, &token.address);
        token.configure_token(&TokenBehaviour::Reenter(attack.clone()));
        world.fund(ASSET_HOSTILE, 60);
        assert_eq!(token.reentry(), (true, false));
        let action = world.withdraw_action();
        let spend = world.proven(WITHDRAWAL, ASSET_HOSTILE, FEE, &action);
        world.accepts("withdrawal around a refused re-entry", &spend, &action);
        assert_eq!(token.reentry(), (true, false));
        assert!(!world.client().is_spent(&nested.nullifiers.0));
        println!("reject re-entry into {function} from a token: host refused");
    }
    token.configure_token(&TokenBehaviour::Honest);
}

pub fn orders(artifacts: &Artifacts) {
    let world = funded(artifacts);
    let good = world.order(&world.adapter, ASSET_A, ASSET_B, MINIMUM);
    let exact = 2 * SOLD as u64;
    let mut cases = Vec::new();
    let mut order = good.clone();
    order.minimum_out = 0;
    cases.push(("zero minimum", PoolError::ZeroMinimum, order));
    order = good.clone();
    order.asset_out = ASSET_A;
    cases.push(("same asset", PoolError::SameAsset, order));
    order = good.clone();
    order.asset_out = UNLISTED_ASSET;
    cases.push(("unlisted bought asset", PoolError::UnknownAsset, order));
    order = good.clone();
    order.asset_out = 0;
    cases.push(("reserved bought asset", PoolError::UnknownAsset, order));
    order = good.clone();
    order.adapter = world.router.clone();
    cases.push(("unlisted adapter", PoolError::AdapterNotAllowed, order));
    order = good.clone();
    order.inner_out = non_canonical(&world.env);
    cases.push(("non-canonical bought note", PoolError::NonCanonicalDigest, order));
    for (name, route) in [
        ("empty route", Bytes::new(&world.env)),
        ("route of one token", world.route(&[ASSET_A])),
        ("route of five tokens", world.route(&[ASSET_A, 3, 3, 3, ASSET_B])),
        ("route with another start", world.route(&[ASSET_HOSTILE, ASSET_B])),
        ("route with another end", world.route(&[ASSET_A, ASSET_HOSTILE])),
        ("route with a loose byte", {
            let mut route = world.route(&[ASSET_A, ASSET_B]);
            route.push_back(0);
            route
        }),
    ] {
        order = good.clone();
        order.route = route;
        cases.push((name, PoolError::AdapterFailed, order));
    }
    order = good.clone();
    order.minimum_out = exact + 1;
    cases.push(("router output below the minimum", PoolError::AdapterFailed, order));
    for (name, expected, order) in cases {
        let action = Action::Swap(order);
        let spend = world.proven(WITHDRAWAL, ASSET_A, FEE, &action);
        world.rejects_fresh(name, expected, &spend, &action);
    }

    let router = HostileClient::new(&world.env, &world.router);
    let mut order = good.clone();
    order.minimum_out = exact;
    let action = Action::Swap(order);
    let spend = world.proven(WITHDRAWAL, ASSET_A, FEE, &action);
    router.configure_router(&world.pair, &1);
    world.rejects_fresh(
        "router delivers less than it promised",
        PoolError::OutputBelowMinimum,
        &spend,
        &action,
    );
    router.configure_router(&world.pair, &0);
    for asset in [ASSET_A, ASSET_B] {
        world.env.mock_all_auths();
        world.token(asset).transfer(&world.user, &world.adapter, &77);
        world.env.set_auths(&[]);
    }
    assert_eq!(world.accepts("swap at the exact minimum", &spend, &action), exact);
    for asset in [ASSET_A, ASSET_B] {
        assert_eq!(world.token(asset).balance(&world.adapter), 77);
    }
    let mut order = world.order(&world.adapter, ASSET_A, ASSET_B, MINIMUM);
    order.route = world.route(&[ASSET_A, ASSET_HOSTILE, ASSET_B]);
    let action = Action::Swap(order);
    let spend = world.proven(WITHDRAWAL, ASSET_A, FEE, &action);
    world.accepts("swap over two hops", &spend, &action);
}

pub fn copied_swap(artifacts: &Artifacts) {
    let world = funded(artifacts);
    let attacker = world.user.clone();
    let order = world.order(&world.adapter, ASSET_A, ASSET_B, MINIMUM);
    let action = Action::Swap(order.clone());
    let spend = world.proven(WITHDRAWAL, ASSET_A, FEE, &action);
    let substitutions: [(&str, fn(&World, &Address, &mut Spend, &mut Order)); 8] = [
        ("bought note", |world, _, _, order| {
            order.inner_out = world.random_bytes()
        }),
        ("adapter", |world, _, _, order| {
            order.adapter = world.hostile_adapter.clone()
        }),
        ("route", |world, _, _, order| {
            order.route = world.route(&[ASSET_A, ASSET_HOSTILE, ASSET_B])
        }),
        ("minimum output", |_, _, _, order| order.minimum_out = 1),
        ("bought asset", |_, _, _, order| order.asset_out = ASSET_HOSTILE),
        ("relayer", |_, attacker, spend, _| spend.relayer = attacker.clone()),
        ("fee", |_, _, spend, _| spend.fee = WITHDRAWAL - 1),
        ("expiry", |_, _, spend, _| spend.expiry_ledger = u32::MAX),
    ];
    for (field, substitute) in substitutions {
        let (mut copied, mut changed) = (spend.clone(), order.clone());
        substitute(&world, &attacker, &mut copied, &mut changed);
        let name = format!("copied swap proof with another {field}");
        world.rejects_fresh(&name, PoolError::ProofRejected, &copied, &Action::Swap(changed));
    }
    let (mut copied, mut stolen) = (spend.clone(), order.clone());
    copied.relayer = attacker.clone();
    stolen.inner_out = world.random_bytes();
    world.rejects_fresh(
        "copied swap proof with the attacker's note and relayer",
        PoolError::ProofRejected,
        &copied,
        &Action::Swap(stolen.clone()),
    );
    let withdraw = Action::Withdraw(world.adapter.clone());
    let withdrawn = world.proven(WITHDRAWAL, ASSET_A, FEE, &withdraw);
    world.rejects_fresh(
        "copied withdraw proof with the attacker's swap",
        PoolError::ProofRejected,
        &withdrawn,
        &Action::Swap(stolen),
    );
    world.accepts("original swap after the attacks", &spend, &action);
}
