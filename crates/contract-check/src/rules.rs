use p3_field::PrimeField32;
use p3_koala_bear::KoalaBear;
use pool::{Key, Order, PoolError, Spend};
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{Address, Bytes, Env};

use crate::world::*;

const FUNDS: u64 = 1_000_000;
const WITHDRAWAL: u64 = 10_000;
const FEE: u64 = 100;

fn funded(artifacts: &Artifacts) -> World {
    let world = World::new(artifacts);
    world.fund(ASSET_A, FUNDS);
    world.report("deposit");
    world.fund(ASSET_B, FUNDS);
    world.advance(1);
    world
}

fn swap_action(world: &World, minimum_out: u64) -> Action {
    Action::Swap(world.order(&world.adapter, ASSET_A, ASSET_B, minimum_out))
}

fn actions(world: &World) -> [(Action, u64, u32, u64); 3] {
    [
        (world.transfer_action(), 0, 0, 0),
        (world.withdraw_action(), WITHDRAWAL, ASSET_A, FEE),
        (swap_action(world, WITHDRAWAL), WITHDRAWAL, ASSET_A, FEE),
    ]
}

pub fn accepted(artifacts: &Artifacts) {
    let world = funded(artifacts);
    for (action, withdrawal, asset, fee) in actions(&world) {
        let spend = world.proven(withdrawal, asset, fee, &action);
        let before = [&world.user, &world.relayer, &world.pool].map(|holder| world.token(ASSET_A).balance(holder));
        let bought = world.token(ASSET_B).balance(&world.pool);
        let result = world.accepts(action.function(), &spend, &action);
        let after = [&world.user, &world.relayer, &world.pool].map(|holder| world.token(ASSET_A).balance(holder));
        let change: [i128; 3] = core::array::from_fn(|index| after[index] - before[index]);
        let (paid, taken) = (i128::from(withdrawal - fee), i128::from(withdrawal));
        match action {
            Action::Transfer(_) => assert_eq!(change, [0; 3]),
            Action::Withdraw(_) => assert_eq!(change, [paid, i128::from(fee), -taken]),
            Action::Swap(_) => {
                assert_eq!(change, [0, i128::from(fee), -taken]);
                assert_eq!(i128::from(result), 2 * paid);
                assert_eq!(world.token(ASSET_B).balance(&world.pool) - bought, 2 * paid);
                assert_eq!(world.token(ASSET_A).balance(&world.adapter), 0);
                assert_eq!(world.token(ASSET_B).balance(&world.adapter), 0);
            }
        }
        world.rejects("replay", PoolError::NullifierSpent, &spend, &action);
    }
    for asset in [ASSET_A, ASSET_B] {
        assert_eq!(world.client().held(&asset), world.token(asset).balance(&world.pool));
    }
    let action = world.withdraw_action();
    let mut short = world.proven(WITHDRAWAL, ASSET_A, FEE, &action);
    short.proof = short.proof.slice(..32);
    world.accepts("withdraw with a 32-byte proof", &short, &action);
    let long = world.proven(WITHDRAWAL, ASSET_A, FEE, &action);
    world.accepts("withdraw with an 84000-byte proof", &long, &action);
    let free = world.proven(WITHDRAWAL, ASSET_A, 0, &action);
    world.accepts("withdraw without fee", &free, &action);
}

pub fn nullifiers_and_commitments(artifacts: &Artifacts) {
    let world = funded(artifacts);
    let action = world.transfer_action();
    let used = world.proven(0, 0, 0, &action);
    world.accepts("transfer", &used, &action);

    for (action, withdrawal, asset, fee) in actions(&world) {
        let base = world.unsigned(withdrawal, asset, fee);
        let mut equal = base.clone();
        equal.nullifiers.1 = equal.nullifiers.0.clone();
        world.prove(&mut equal, &action);
        world.rejects_fresh("equal nullifiers", PoolError::EqualNullifiers, &equal, &action);

        for (name, first, second) in [
            ("reused first nullifier", true, false),
            ("reused second nullifier", false, true),
            ("reused pair, reversed", true, true),
        ] {
            let mut spend = base.clone();
            if first {
                spend.nullifiers.0 = used.nullifiers.1.clone();
            }
            if second {
                spend.nullifiers.1 = used.nullifiers.0.clone();
            }
            world.prove(&mut spend, &action);
            world.rejects(name, PoolError::NullifierSpent, &spend, &action);
        }

        let mut twins = base.clone();
        twins.commitments.1 = twins.commitments.0.clone();
        world.prove(&mut twins, &action);
        world.rejects_fresh("equal commitments", PoolError::DuplicateCommitment, &twins, &action);
        for position in 0..2 {
            let mut stale = base.clone();
            let known = world.bytes(&world.leaves.borrow()[position]);
            if position == 0 {
                stale.commitments.0 = known;
            } else {
                stale.commitments.1 = known;
            }
            world.prove(&mut stale, &action);
            world.rejects_fresh(
                "commitment already in the tree",
                PoolError::DuplicateCommitment,
                &stale,
                &action,
            );
        }
    }

    let inner = world.random_bytes();
    world.deposit(ASSET_A, 7, &inner).expect("first deposit is valid");
    let before = world.fingerprint();
    assert_eq!(world.deposit(ASSET_A, 7, &inner), Err(PoolError::DuplicateCommitment));
    assert_eq!(world.fingerprint(), before);
    world
        .deposit(ASSET_A, 8, &inner)
        .expect("another value is another note");
    world
        .deposit(ASSET_B, 7, &inner)
        .expect("another asset is another note");
    println!("reject duplicate deposit: DuplicateCommitment");

    copied_bought_note(&world);
    world.matches_reference();
}

fn copied_bought_note(world: &World) {
    let order = world.order(&world.adapter, ASSET_A, ASSET_B, WITHDRAWAL);
    let got = 2 * (WITHDRAWAL - FEE);
    let index = world.deposit(ASSET_B, got, &order.inner_out).expect("front-run note");
    let action = Action::Swap(order.clone());
    let spend = world.proven(WITHDRAWAL, ASSET_A, FEE, &action);
    world.accepts("swap whose bought note was front-run", &spend, &action);
    let leaves = world.leaves.borrow().clone();
    assert_eq!(leaves[index as usize], leaves[leaves.len() - 1]);
    assert_eq!(
        world.deposit(ASSET_B, got, &order.inner_out),
        Err(PoolError::DuplicateCommitment)
    );

    let action = swap_action(world, WITHDRAWAL);
    let spend = world.proven(WITHDRAWAL, ASSET_A, FEE, &action);
    world.accepts("swap before its bought note is copied", &spend, &action);
    let Action::Swap(order) = action else { unreachable!() };
    world
        .deposit(ASSET_B, got, &order.inner_out)
        .expect("a copy of a bought note only gives its owner money");
}

pub fn statement_binding(artifacts: &Artifacts) {
    let world = funded(artifacts);
    let first_root = world.client().root();
    world.advance(1);
    world.fund(ASSET_A, FUNDS);
    let mutations: [(&str, fn(&World, &mut Spend)); 8] = [
        ("first nullifier", |world, spend| {
            spend.nullifiers.0 = world.random_bytes()
        }),
        ("second nullifier", |world, spend| {
            spend.nullifiers.1 = world.random_bytes()
        }),
        ("swapped nullifiers", |_, spend| {
            core::mem::swap(&mut spend.nullifiers.0, &mut spend.nullifiers.1)
        }),
        ("first commitment", |world, spend| {
            spend.commitments.0 = world.random_bytes()
        }),
        ("second commitment", |world, spend| {
            spend.commitments.1 = world.random_bytes()
        }),
        ("expiry", |_, spend| spend.expiry_ledger += 1),
        ("relayer", |world, spend| spend.relayer = world.user.clone()),
        ("proof byte", |_, spend| {
            let byte = spend.proof.get(0).expect("proof is not empty");
            spend.proof.set(0, byte ^ 1)
        }),
    ];
    for (action, withdrawal, asset, fee) in actions(&world) {
        let spend = world.proven(withdrawal, asset, fee, &action);
        for (field, mutate) in &mutations {
            let mut changed = spend.clone();
            mutate(&world, &mut changed);
            let name = format!("{} with changed {field}", action.function());
            world.rejects_fresh(&name, PoolError::ProofRejected, &changed, &action);
        }
        let mut changed = spend.clone();
        changed.root = first_root.clone();
        world.rejects_fresh("another known root", PoolError::ProofRejected, &changed, &action);
        changed = spend.clone();
        changed.proof = Bytes::new(&world.env);
        world.rejects_fresh("empty proof", PoolError::ProofRejected, &changed, &action);
        if withdrawal > 0 {
            let mutations: [(&str, fn(&mut Spend)); 3] = [
                ("withdrawal", |spend| spend.withdrawal += 1),
                ("fee", |spend| spend.fee += 1),
                ("asset", |spend| spend.asset = ASSET_HOSTILE),
            ];
            for (field, mutate) in mutations {
                let mut changed = spend.clone();
                mutate(&mut changed);
                let name = format!("{} with changed {field}", action.function());
                world.rejects_fresh(&name, PoolError::ProofRejected, &changed, &action);
            }
        }
        for (other, _, _, _) in actions(&world) {
            if other.function() == action.function() {
                continue;
            }
            let (name, expected) = match (&action, &other) {
                (Action::Transfer(_), _) => ("transfer proof as a public spend", PoolError::ZeroAmount),
                (_, Action::Transfer(_)) => ("public spend proof as a transfer", PoolError::TransferNotPrivate),
                _ => ("withdraw and swap proofs exchanged", PoolError::ProofRejected),
            };
            world.rejects_fresh(name, expected, &spend, &other);
        }
        world.accepts("unchanged spend after every rejection", &spend, &action);
    }
    bodies(&world);
}

fn bodies(world: &World) {
    let transfer = world.transfer_action();
    let spend = world.proven(0, 0, 0, &transfer);
    for (name, envelopes) in [
        ("first envelope", (world.envelope(9), world.envelope(2))),
        ("second envelope", (world.envelope(1), world.envelope(9))),
        ("envelope order", (world.envelope(2), world.envelope(1))),
    ] {
        world.rejects_fresh(name, PoolError::ProofRejected, &spend, &Action::Transfer(envelopes));
    }
    let withdraw = world.withdraw_action();
    let spend = world.proven(WITHDRAWAL, ASSET_A, FEE, &withdraw);
    let redirected = Action::Withdraw(world.relayer.clone());
    world.rejects_fresh("recipient", PoolError::ProofRejected, &spend, &redirected);

    let order = world.order(&world.adapter, ASSET_A, ASSET_B, WITHDRAWAL);
    let spend = world.proven(WITHDRAWAL, ASSET_A, FEE, &Action::Swap(order.clone()));
    let mutations: [(&str, fn(&World, &mut Order)); 5] = [
        ("adapter", |world, order| order.adapter = world.hostile_adapter.clone()),
        ("bought asset", |_, order| order.asset_out = ASSET_HOSTILE),
        ("minimum output", |_, order| order.minimum_out -= 1),
        ("bought note", |world, order| order.inner_out = world.random_bytes()),
        ("route", |world, order| {
            order.route = world.route(&[ASSET_A, ASSET_HOSTILE, ASSET_B])
        }),
    ];
    for (name, mutate) in mutations {
        let mut changed = order.clone();
        mutate(world, &mut changed);
        world.rejects_fresh(name, PoolError::ProofRejected, &spend, &Action::Swap(changed));
    }
}

pub fn signed_arguments(artifacts: &Artifacts) {
    let world = funded(artifacts);
    let first_root = world.client().root();
    world.fund(ASSET_A, FUNDS);
    world.advance(1);
    for (action, withdrawal, asset, fee) in actions(&world) {
        let spend = world.proven(withdrawal, asset, fee, &action);
        let mut changes: Vec<(&str, Spend, Action)> = Vec::new();
        let mut change = |name, mutate: &dyn Fn(&mut Spend)| {
            let mut changed = spend.clone();
            mutate(&mut changed);
            changes.push((name, changed, action.clone()));
        };
        change("root", &|spend| spend.root = first_root.clone());
        change("first nullifier", &|spend| spend.nullifiers.0 = world.random_bytes());
        change("second nullifier", &|spend| spend.nullifiers.1 = world.random_bytes());
        change("first commitment", &|spend| spend.commitments.0 = world.random_bytes());
        change("second commitment", &|spend| spend.commitments.1 = world.random_bytes());
        change("expiry", &|spend| spend.expiry_ledger += 1);
        change("relayer", &|spend| spend.relayer = world.user.clone());
        if withdrawal > 0 {
            change("withdrawal", &|spend| spend.withdrawal += 1);
            change("fee", &|spend| spend.fee += 1);
            change("asset", &|spend| spend.asset = ASSET_HOSTILE);
        }
        for (name, body) in changed_bodies(&world, &action) {
            changes.push((name, spend.clone(), body));
        }
        for (name, changed, body) in &changes {
            let mut reproven = changed.clone();
            world.prove(&mut reproven, body);
            for candidate in [changed, &reproven] {
                world.approve(&world.relayer, &spend, &action);
                assert!(
                    refused_by_host(&world, candidate, body),
                    "{} with another {name}",
                    action.function()
                );
            }
        }
        println!(
            "reject {} arguments changed after the relayer signed: {} fields, with the old and with a new proof",
            action.function(),
            changes.len()
        );
        world.accepts("signed arguments", &spend, &action);
    }
}

fn changed_bodies(world: &World, action: &Action) -> Vec<(&'static str, Action)> {
    match action {
        Action::Transfer((first, second)) => vec![
            ("first envelope", Action::Transfer((world.envelope(9), second.clone()))),
            ("second envelope", Action::Transfer((first.clone(), world.envelope(9)))),
            ("envelope order", Action::Transfer((second.clone(), first.clone()))),
        ],
        Action::Withdraw(_) => vec![("recipient", Action::Withdraw(world.relayer.clone()))],
        Action::Swap(order) => {
            let changed = |mutate: &dyn Fn(&mut Order)| {
                let mut changed = order.clone();
                mutate(&mut changed);
                Action::Swap(changed)
            };
            vec![
                (
                    "adapter",
                    changed(&|order| order.adapter = world.hostile_adapter.clone()),
                ),
                ("bought asset", changed(&|order| order.asset_out = ASSET_HOSTILE)),
                ("minimum output", changed(&|order| order.minimum_out -= 1)),
                ("bought note", changed(&|order| order.inner_out = world.random_bytes())),
                (
                    "route",
                    changed(&|order| order.route = world.route(&[ASSET_A, ASSET_HOSTILE, ASSET_B])),
                ),
            ]
        }
    }
}

fn refused_by_host(world: &World, spend: &Spend, action: &Action) -> bool {
    let before = world.fingerprint();
    let client = world.client();
    let refused = match action {
        Action::Transfer(envelopes) => matches!(client.try_transfer(spend, envelopes), Err(Err(_))),
        Action::Withdraw(recipient) => matches!(client.try_withdraw(spend, recipient), Err(Err(_))),
        Action::Swap(order) => matches!(client.try_swap(spend, order), Err(Err(_))),
    };
    refused && before == world.fingerprint() && !client.is_spent(&spend.nullifiers.0)
}

pub fn deployments(artifacts: &Artifacts) {
    let world = funded(artifacts);
    let network = world.env.ledger().network_id().to_array();
    for (action, withdrawal, asset, fee) in actions(&world) {
        let spend = world.proven(withdrawal, asset, fee, &action);
        world.env.ledger().set_network_id([7; 32]);
        world.rejects_fresh("another network", PoolError::ProofRejected, &spend, &action);
        world.env.ledger().set_network_id(network);
        let mut foreign = spend.clone();
        let elsewhere = Address::generate(&world.env);
        world.prove_as(&mut foreign, &action, &elsewhere, &world.verifier);
        world.rejects_fresh("proof for another pool", PoolError::ProofRejected, &foreign, &action);
        world.prove_as(&mut foreign, &action, &world.pool, &elsewhere);
        world.rejects_fresh(
            "proof for another verifier",
            PoolError::ProofRejected,
            &foreign,
            &action,
        );
        world.accepts("same proof on its own pool", &spend, &action);
    }
}

pub fn arguments(artifacts: &Artifacts) {
    let world = funded(artifacts);
    let env: &Env = &world.env;
    let bad = non_canonical(env);
    let before = world.fingerprint();
    for (name, expected, asset, amount, inner) in [
        (
            "non-canonical inner",
            PoolError::NonCanonicalDigest,
            ASSET_A,
            1,
            bad.clone(),
        ),
        ("zero deposit", PoolError::ZeroAmount, ASSET_A, 0, world.random_bytes()),
        (
            "deposit of an unlisted asset",
            PoolError::UnknownAsset,
            UNLISTED_ASSET,
            1,
            world.random_bytes(),
        ),
        (
            "deposit of an asset plus the field order",
            PoolError::UnknownAsset,
            ASSET_A + KoalaBear::ORDER_U32,
            1,
            world.random_bytes(),
        ),
    ] {
        assert_eq!(world.deposit(asset, amount, &inner), Err(expected), "{name}");
        println!("reject {name}: {expected:?}");
    }
    assert_eq!(world.fingerprint(), before);

    for (action, withdrawal, asset, fee) in actions(&world) {
        let base = world.unsigned(withdrawal, asset, fee);
        for position in 0..5 {
            let mut spend = base.clone();
            *[
                &mut spend.root,
                &mut spend.nullifiers.0,
                &mut spend.nullifiers.1,
                &mut spend.commitments.0,
                &mut spend.commitments.1,
            ][position] = bad.clone();
            world.prove(&mut spend, &action);
            world.rejects_fresh("non-canonical digest", PoolError::NonCanonicalDigest, &spend, &action);
        }
        let mut spend = base.clone();
        spend.root = world.random_bytes();
        world.prove(&mut spend, &action);
        world.rejects_fresh("unknown root", PoolError::UnknownRoot, &spend, &action);
        spend.root = soroban_sdk::BytesN::from_array(env, &[0; 32]);
        world.prove(&mut spend, &action);
        world.rejects_fresh("zero root", PoolError::UnknownRoot, &spend, &action);

        let spend = world.proven(withdrawal, asset, fee, &action);
        env.set_auths(&[]);
        assert!(refused(&world, &spend, &action), "missing relayer authorization");
        world.approve(&world.user, &spend, &action);
        assert!(refused(&world, &spend, &action), "wrong relayer authorization");
        println!(
            "reject {} without the bound relayer: authorization failure",
            action.function()
        );
        if withdrawal > 0 {
            for fee in [withdrawal, withdrawal + 1, u64::MAX] {
                let spend = world.proven(withdrawal, asset, fee, &action);
                world.rejects_fresh(
                    "fee not below withdrawal",
                    PoolError::FeeNotBelowWithdrawal,
                    &spend,
                    &action,
                );
            }
            let spend = world.proven(0, asset, 0, &action);
            world.rejects_fresh("zero withdrawal", PoolError::ZeroAmount, &spend, &action);
            let spend = world.proven(withdrawal, 0, fee, &action);
            world.rejects_fresh("reserved asset", PoolError::UnknownAsset, &spend, &action);
            let spend = world.proven(withdrawal, UNLISTED_ASSET, fee, &action);
            world.rejects_fresh("unlisted asset", PoolError::UnknownAsset, &spend, &action);
            let spend = world.proven(withdrawal, asset + KoalaBear::ORDER_U32, fee, &action);
            world.rejects_fresh("asset plus the field order", PoolError::UnknownAsset, &spend, &action);
            let spend = world.proven(FUNDS + 1, asset, fee, &action);
            world.rejects_fresh("withdrawal above held", PoolError::HeldExceeded, &spend, &action);
        }
    }
    let transfer = world.transfer_action();
    for (name, withdrawal, asset, fee) in [
        ("transfer with an asset", 0, ASSET_A, 0),
        ("transfer with a withdrawal", 5, 0, 0),
        ("transfer with a fee", 0, 0, 5),
        ("transfer with every public field", 5, ASSET_A, 1),
    ] {
        let spend = world.proven(withdrawal, asset, fee, &transfer);
        world.rejects_fresh(name, PoolError::TransferNotPrivate, &spend, &transfer);
    }
    let long = Bytes::from_slice(env, &[0; 1218]);
    let short = Bytes::from_slice(env, &[0; 1216]);
    for envelopes in [
        (long.clone(), world.envelope(1)),
        (world.envelope(1), short),
        (Bytes::new(env), world.envelope(1)),
    ] {
        let action = Action::Transfer(envelopes);
        let spend = world.proven(0, 0, 0, &action);
        world.rejects_fresh("envelope length", PoolError::EnvelopeLength, &spend, &action);
    }
    let action = Action::Withdraw(world.pool.clone());
    let spend = world.proven(WITHDRAWAL, ASSET_A, FEE, &action);
    world.rejects_fresh("withdrawal to the pool", PoolError::RecipientIsPool, &spend, &action);
    accounts(&world);
    let order = world.order(&world.adapter, ASSET_A, ASSET_B, WITHDRAWAL);
    let action = Action::Swap(Order {
        asset_out: ASSET_B + KoalaBear::ORDER_U32,
        ..order
    });
    let spend = world.proven(WITHDRAWAL, ASSET_A, FEE, &action);
    world.rejects_fresh(
        "bought asset plus the field order",
        PoolError::UnknownAsset,
        &spend,
        &action,
    );
}

fn accounts(world: &World) {
    let env = &world.env;
    let relayer = Address::from_str(env, "GAQQ56YHM72Q4H3G7AC53WHCLHRP5MC4OFOXRU47PCQU2IQG33XMEO6Y");
    let action = world.transfer_action();
    let mut spend = world.unsigned(0, 0, 0);
    spend.relayer = relayer.clone();
    world.prove(&mut spend, &action);
    env.mock_all_auths();
    world.call(&spend, &action).expect("account relayers are supported");
    assert_eq!(env.auths()[0].0, relayer);
    env.set_auths(&[]);
    println!("accept account address as relayer");
}

fn refused(world: &World, spend: &Spend, action: &Action) -> bool {
    let before = world.fingerprint();
    let client = world.client();
    let refused = match action {
        Action::Transfer(envelopes) => client.try_transfer(spend, envelopes).is_err(),
        Action::Withdraw(recipient) => client.try_withdraw(spend, recipient).is_err(),
        Action::Swap(order) => client.try_swap(spend, order).is_err(),
    };
    refused && before == world.fingerprint() && !client.is_spent(&spend.nullifiers.0)
}

pub fn expiry(artifacts: &Artifacts) {
    for index in 0..3 {
        let world = funded(artifacts);
        let (action, withdrawal, asset, fee) = actions(&world)[index].clone();
        let spend = world.proven(withdrawal, asset, fee, &action);
        world.env.ledger().set_sequence_number(EXPIRY + 1);
        world.rejects_fresh("expired spend", PoolError::Expired, &spend, &action);
        world.env.ledger().set_sequence_number(EXPIRY);
        world.accepts("spend in its last ledger", &spend, &action);
    }
}

fn asset_limit(world: &World) {
    let client = world.client();
    let set_count = |count: u32| {
        world.env.as_contract(&world.pool, || {
            world.env.storage().instance().set(&Key::AssetCount, &count);
        });
    };
    let listed = client.asset_count();
    let token = || {
        let issuer = Address::generate(&world.env);
        world.env.register_stellar_asset_contract_v2(issuer).address()
    };
    set_count(KoalaBear::ORDER_U32 - 2);
    assert_eq!(
        outcome(client.try_list_asset(&token()), |id| id),
        Ok(KoalaBear::ORDER_U32 - 1)
    );
    for count in [KoalaBear::ORDER_U32 - 1, u32::MAX] {
        set_count(count);
        assert_eq!(
            outcome(client.try_list_asset(&token()), |id| id),
            Err(PoolError::AssetLimit)
        );
    }
    set_count(listed);
    println!("reject asset numbers at the field order: AssetLimit");
}

pub fn administration(artifacts: &Artifacts) {
    let world = funded(artifacts);
    let client = world.client();
    let env = &world.env;
    env.set_auths(&[]);
    assert!(client.try_list_asset(&world.user).is_err());
    assert!(client.try_set_adapter(&world.user, &true).is_err());
    assert!(client.try_set_deposits_paused(&true).is_err());
    assert!(client.try_set_swaps_paused(&true).is_err());
    println!("reject administration without the admin: 4 functions");

    env.mock_all_auths();
    assert_eq!(
        outcome(client.try_list_asset(&world.tokens[0]), |id| id),
        Err(PoolError::AssetAlreadyListed)
    );
    assert_eq!(
        outcome(client.try_list_asset(&world.pool), |id| id),
        Err(PoolError::InvalidToken)
    );
    assert_eq!(
        outcome(client.try_list_asset(&world.user), |id| id),
        Err(PoolError::TokenFailed)
    );
    assert_eq!(client.asset_count(), 3);
    asset_limit(&world);
    client.set_deposits_paused(&true);
    client.set_swaps_paused(&true);
    env.set_auths(&[]);
    assert_eq!(
        world.deposit(ASSET_A, 1, &world.random_bytes()),
        Err(PoolError::DepositsPaused)
    );
    for (action, withdrawal, asset, fee) in actions(&world) {
        let spend = world.proven(withdrawal, asset, fee, &action);
        if matches!(action, Action::Swap(_)) {
            world.rejects_fresh("swap while paused", PoolError::SwapsPaused, &spend, &action);
        } else {
            world.accepts("spend while everything is paused", &spend, &action);
        }
    }
    env.mock_all_auths();
    client.set_deposits_paused(&false);
    client.set_swaps_paused(&false);
    client.set_adapter(&world.adapter, &false);
    env.set_auths(&[]);
    world.fund(ASSET_A, 1);
    let action = swap_action(&world, WITHDRAWAL);
    let spend = world.proven(WITHDRAWAL, ASSET_A, FEE, &action);
    world.rejects_fresh("removed adapter", PoolError::AdapterNotAllowed, &spend, &action);
    env.mock_all_auths();
    client.set_adapter(&world.adapter, &true);
    env.set_auths(&[]);
    world.accepts("swap after the adapter returns", &spend, &action);
}
