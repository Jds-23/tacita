use pool::{Key, PoolError, Tree};
use soroban_sdk::testutils::Deployer as _;
use soroban_sdk::testutils::storage::Persistent as _;
use soroban_sdk::{Bytes, BytesN};
use spec::note::encode_digest;

use crate::reference::ReferenceTree;
use crate::world::*;

const HISTORY: u32 = 256;
const CHUNK: usize = 256;
const MIXED_OPERATIONS: usize = 160;
const LEDGERS_PER_DAY: u32 = 17_280;

pub fn growth(artifacts: &Artifacts) {
    let world = World::new(artifacts);
    world.matches_reference();
    world.fund(ASSET_A, 1 << 40);
    let mut maximum = [0i64; 3];
    for step in 0..MIXED_OPERATIONS {
        let kind = (step * 7 + step / 5) % 4;
        match kind {
            0 => world.fund(ASSET_B, step as u64 + 1),
            1 => submit(&world, 0, 0, world.transfer_action()),
            2 => submit(&world, 9, ASSET_A, world.withdraw_action()),
            _ => {
                let order = world.order(&world.adapter, ASSET_A, ASSET_B, 1);
                submit(&world, 9, ASSET_A, Action::Swap(order));
            }
        }
        let instructions = world.env.cost_estimate().resources().instructions;
        let batch = [0, 1, 1, 2][kind];
        maximum[batch] = maximum[batch].max(instructions);
        world.matches_reference();
        if step % 3 == 0 {
            world.advance(1);
        }
    }
    let leaves = world.leaves.borrow();
    assert!(leaves.len() > CHUNK);
    let client = world.client();
    for chunk in 0..=leaves.len() / CHUNK + 1 {
        let start = (chunk * CHUNK).min(leaves.len());
        let end = (start + CHUNK).min(leaves.len());
        let expected: Vec<u8> = leaves[start..end].iter().flat_map(encode_digest).collect();
        assert_eq!(client.leaves(&(chunk as u32)), Bytes::from_slice(&world.env, &expected));
    }
    assert_eq!(client.leaves(&u32::MAX), Bytes::new(&world.env));
    println!(
        "tree matches the reference after each of {MIXED_OPERATIONS} operations: leaves={} cpu_max deposit={} two_leaves={} swap={}",
        leaves.len(),
        maximum[0],
        maximum[1],
        maximum[2]
    );
}

fn submit(world: &World, withdrawal: u64, asset: u32, action: Action) {
    let mut spend = world.unsigned(withdrawal, asset, 0);
    spend.expiry_ledger = u32::MAX;
    world.prove(&mut spend, &action);
    world.submit(&spend, &action).expect("mixed operation is valid");
}

pub fn root_history(artifacts: &Artifacts) {
    let world = World::new(artifacts);
    let client = world.client();
    let empty = client.root();
    assert!(client.is_known_root(&empty));
    world.fund(ASSET_A, 5);
    assert!(client.is_known_root(&empty));
    world.advance(1);
    world.fund(ASSET_A, 5);
    let old = client.root();
    world.advance(1);
    for _ in 0..HISTORY + 44 {
        world.fund(ASSET_A, 5);
    }
    assert!(client.is_known_root(&old));
    println!("300 deposits in one ledger keep the older root");
    for _ in 0..HISTORY - 2 {
        world.advance(1);
        world.fund(ASSET_A, 5);
    }
    assert!(client.is_known_root(&old));
    let action = world.transfer_action();
    let mut spend = world.unsigned(0, 0, 0);
    spend.root = old.clone();
    spend.expiry_ledger = u32::MAX;
    world.prove(&mut spend, &action);
    let mut aged = spend.clone();
    aged.nullifiers = (world.random_bytes(), world.random_bytes());
    aged.commitments = (world.random_bytes(), world.random_bytes());
    world.prove(&mut aged, &action);
    world.accepts("spend against the oldest kept root", &spend, &action);
    assert!(client.is_known_root(&old));
    world.advance(1);
    world.fund(ASSET_A, 5);
    assert!(!client.is_known_root(&old));
    world.rejects_fresh("aged root", PoolError::UnknownRoot, &aged, &action);
}

fn overwrite(world: &World, next_index: u32, reference: &mut ReferenceTree) {
    let mut frontier = [0u8; 1024];
    for level in 0..32usize {
        let completed = u64::from(next_index) >> level;
        if completed % 2 == 1 {
            let digest = world.random();
            frontier[level * 32..][..32].copy_from_slice(&encode_digest(&digest));
            reference.plant(level, completed - 1, digest);
        }
    }
    world.env.as_contract(&world.pool, || {
        let storage = world.env.storage().persistent();
        let mut tree: Tree = storage.get(&Key::Tree).expect("tree exists");
        tree.next_index = next_index;
        tree.frontier = BytesN::from_array(&world.env, &frontier);
        storage.set(&Key::Tree, &tree);
    });
}

pub fn distant_positions(artifacts: &Artifacts) {
    let starts = [
        0xff,
        0x7fff_ffff,
        0x5555_5555,
        0xaaaa_aaaa,
        0xffff_fff0,
        0x8000_0000,
        0x1_0001,
    ];
    let world = World::new(artifacts);
    world.fund(ASSET_A, 1 << 40);
    let mut worst = 0;
    for start in starts {
        let mut reference = ReferenceTree::new();
        overwrite(&world, start, &mut reference);
        let mut next = u64::from(start);
        for batch in [3usize, 1, 2, 3] {
            let action = Action::Swap(world.order(&world.adapter, ASSET_A, ASSET_B, 1));
            let before = world.leaves.borrow().len();
            match batch {
                1 => {
                    let inner = world.random();
                    let index = raw_deposit(&world, &inner);
                    assert_eq!(u64::from(index), next);
                    reference.plant(0, next, spec::note::commitment(&inner, 5, asset_element()));
                }
                2 => {
                    let action = world.transfer_action();
                    let spend = world.proven(0, 0, 0, &action);
                    world.authorize_relayer(&spend, &action);
                    assert_eq!(world.call(&spend, &action), Ok(next));
                    plant_pair(&mut reference, next, &spend);
                }
                _ => {
                    let spend = world.proven(9, ASSET_A, 0, &action);
                    world.authorize_relayer(&spend, &action);
                    let got = world.call(&spend, &action).expect("swap is valid");
                    worst = worst.max(world.env.cost_estimate().resources().instructions);
                    plant_pair(&mut reference, next, &spend);
                    let Action::Swap(order) = &action else { unreachable!() };
                    let inner = spec::note::decode_digest(&order.inner_out.to_array()).expect("canonical");
                    reference.plant(0, next + 2, spec::note::commitment(&inner, got, bought_element()));
                }
            }
            assert_eq!(before, world.leaves.borrow().len());
            next += batch as u64;
            assert_eq!(world.client().next_index(), next as u32);
            assert_eq!(world.client().root(), world.bytes(&reference.root()));
        }
    }
    println!(
        "tree matches the reference at {} distant positions: swap_cpu_max={worst}",
        starts.len()
    );
    overwrite(&world, u32::MAX - 1, &mut ReferenceTree::new());
    let action = world.transfer_action();
    let spend = world.proven(0, 0, 0, &action);
    world.rejects_fresh("full tree", PoolError::TreeFull, &spend, &action);
}

fn asset_element() -> p3_koala_bear::KoalaBear {
    p3_field::PrimeCharacteristicRing::from_u32(ASSET_A)
}

fn bought_element() -> p3_koala_bear::KoalaBear {
    p3_field::PrimeCharacteristicRing::from_u32(ASSET_B)
}

fn plant_pair(reference: &mut ReferenceTree, next: u64, spend: &pool::Spend) {
    for (offset, bytes) in [&spend.commitments.0, &spend.commitments.1].into_iter().enumerate() {
        let digest = spec::note::decode_digest(&bytes.to_array()).expect("canonical");
        reference.plant(0, next + offset as u64, digest);
    }
}

fn raw_deposit(world: &World, inner: &crate::reference::Digest) -> u32 {
    world.env.mock_all_auths();
    let index = world.client().deposit(&world.user, &ASSET_A, &5, &world.bytes(inner));
    world.env.set_auths(&[]);
    index
}

pub fn lifetimes(artifacts: &Artifacts) {
    let world = World::new(artifacts);
    world.fund(ASSET_A, 1 << 20);
    let action = world.withdraw_action();
    let first = world.proven(9, ASSET_A, 0, &action);
    world.accepts("withdraw", &first, &action);
    let ttl = |key: &Key| {
        world
            .env
            .as_contract(&world.pool, || world.env.storage().persistent().get_ttl(key))
    };
    let created = ttl(&Key::Nullifier(first.nullifiers.0.clone()));
    assert!(created >= 119 * LEDGERS_PER_DAY);
    world.advance(100 * LEDGERS_PER_DAY);
    let mut second = world.unsigned(9, ASSET_A, 0);
    second.expiry_ledger = u32::MAX;
    world.prove(&mut second, &action);
    world.submit(&second, &action).expect("withdrawal after 100 days");
    for key in [
        Key::Tree,
        Key::Leaves(0),
        Key::Held(ASSET_A),
        Key::Asset(ASSET_A),
        Key::Nullifier(second.nullifiers.0.clone()),
        Key::Commitment(second.commitments.1.clone()),
    ] {
        assert!(ttl(&key) >= 119 * LEDGERS_PER_DAY);
    }
    let deployer = world.env.deployer();
    assert!(deployer.get_contract_instance_ttl(&world.pool) >= 119 * LEDGERS_PER_DAY);
    assert!(deployer.get_contract_code_ttl(&world.pool) >= 119 * LEDGERS_PER_DAY);
    let mut replay = first.clone();
    replay.root = world.client().root();
    replay.expiry_ledger = u32::MAX;
    world.prove(&mut replay, &action);
    world.rejects("nullifier after 100 days", PoolError::NullifierSpent, &replay, &action);
    println!("touched entries are renewed to 120 days");
}
