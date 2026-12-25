use std::collections::{BTreeMap, BTreeSet};

use api::encoding::{Amount, Hex32, HexBytes, encode_hex};
use api::pool::{DepositCall, EventBody, PoolEvent, SpendCall};
use client::address::Address;
use client::context::StellarAddress;
use client::history::{HistoryKind, memo_from_text, memo_to_text, recipient_prefix};
use client::keys::{DEPOSIT_GAP_LIMIT, Keys, Seed, SpendKey, ViewingKey};
use client::note::OwnedNote;
use client::pending::{Intent, MAXIMUM_EXPIRY_LEDGERS};
use client::request::Prover;
use client::request::{RequestError, SwapOrder, Terms, UnprovenSpend};
use client::select::Selection;
use client::wallet::{Batch, SyncError, Wallet};
use client_prover::SpendProver;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use crate::pool::{
    ADAPTER, ASSETS, OTHER_POOL, POOL, PoolError, RECIPIENT, RELAYER, ROUTE, SimulatedPool, StubProver, VERIFIER,
    context, quote,
};

pub const EXPIRY: u32 = 20;
const RANDOM_OPERATIONS: usize = 400;
const PEOPLE: usize = 3;

pub struct Person {
    pub seed: Seed,
    pub spend: SpendKey,
    pub wallet: Wallet,
}

impl Person {
    pub fn new(seed: u8) -> Self {
        let seed = Seed::new([seed; 32]);
        let context = context(1);
        let keys = Keys::derive(&seed, &context);
        Self {
            seed,
            spend: keys.spend,
            wallet: Wallet::new(context, keys.viewing),
        }
    }

    pub fn sync(&mut self, pool: &SimulatedPool) {
        let batch = pool.batch(self.wallet.next_index());
        self.wallet.apply(&batch).expect("pool state is consistent");
    }

    pub fn balance(&self, asset: u32) -> u128 {
        let balances = self.wallet.balances();
        balances
            .iter()
            .find(|balance| balance.asset == asset)
            .map_or(0, |balance| balance.available + balance.pending)
    }

    pub fn kinds(&self) -> Vec<HistoryKind> {
        self.wallet.history().iter().map(|entry| entry.kind.clone()).collect()
    }
}

pub fn terms(pool: &SimulatedPool, fee: u64) -> Terms {
    Terms {
        relayer: StellarAddress::parse(RELAYER).expect("relayer"),
        fee,
        expiry_ledger: pool.ledger + EXPIRY,
        intent: Intent::New,
    }
}

pub fn order(asset_out: u32, minimum_out: u64) -> SwapOrder {
    SwapOrder {
        adapter: StellarAddress::parse_contract(ADAPTER).expect("adapter"),
        asset_out,
        minimum_out,
        route: ROUTE.to_vec(),
    }
}

pub fn recipient() -> StellarAddress {
    StellarAddress::parse(RECIPIENT).expect("recipient")
}

pub fn prove(unproven: UnprovenSpend) -> SpendCall {
    unproven.prove(&StubProver).expect("witness satisfies the relation")
}

pub fn deposit(person: &Person, pool: &mut SimulatedPool, asset: u32, amount: u64) {
    let prepared = person.wallet.prepare_deposit(asset, amount).expect("deposit is valid");
    pool.deposit(&prepared.call).expect("deposit is accepted");
    pool.ledger += 1;
}

pub fn spend(pool: &mut SimulatedPool, unproven: UnprovenSpend) {
    let call = prove(unproven);
    let text = serde_json::to_string(&call).expect("call serializes");
    let decoded: SpendCall = serde_json::from_str(&text).expect("call deserializes");
    assert_eq!(decoded, call);
    pool.spend(&decoded).expect("spend is accepted");
    pool.ledger += 1;
}

type Snapshot = (
    Vec<OwnedNote>,
    Vec<client::history::HistoryEntry>,
    u32,
    u32,
    u32,
    String,
);

fn snapshot(wallet: &Wallet) -> Snapshot {
    (
        wallet.notes().to_vec(),
        wallet.history().to_vec(),
        wallet.next_deposit(),
        wallet.next_index(),
        wallet.ledger(),
        format!(
            "{:?} {:?} {:?}",
            wallet.tree().root(),
            wallet.address(),
            wallet.balances()
        ),
    )
}

pub fn assert_recovers(person: &Person, pool: &SimulatedPool) {
    let keys = Keys::derive(
        &Seed::from_text(&person.seed.to_text()).expect("seed text"),
        &context(1),
    );
    let mut recovered = Wallet::new(context(1), keys.viewing);
    let events = serde_json::to_string(&pool.events).expect("events serialize");
    let batch = Batch {
        events: serde_json::from_str(&events).expect("events deserialize"),
        ..pool.batch(0)
    };
    recovered.apply(&batch).expect("recovery is consistent");
    assert_eq!(snapshot(&recovered), snapshot(&person.wallet));
}

pub fn sequence() -> String {
    let mut pool = SimulatedPool::new();
    let (mut alice, mut bob) = (Person::new(1), Person::new(2));
    for amount in [100, 250, 400] {
        deposit(&alice, &mut pool, 1, amount);
        alice.sync(&pool);
    }
    assert_eq!(alice.balance(1), 750);
    let memo = memo_from_text("rent \u{202e}").expect("memo fits");
    let bob_address = Address::from_text(&bob.wallet.address().to_text(), &context(1)).expect("address text");
    let transfer = alice
        .wallet
        .prepare_transfer(&alice.spend, &bob_address, (1, 420), &memo, &terms(&pool, 0))
        .expect("transfer is funded");
    spend(&mut pool, transfer);
    alice.sync(&pool);
    bob.sync(&pool);
    assert_eq!((alice.balance(1), bob.balance(1)), (330, 420));
    let swap = bob
        .wallet
        .prepare_swap(&bob.spend, (1, 300), &order(2, quote(290)), &terms(&pool, 10))
        .expect("swap is funded");
    spend(&mut pool, swap);
    bob.sync(&pool);
    assert_eq!((bob.balance(1), bob.balance(2)), (120, u128::from(quote(290))));
    let withdraw = bob
        .wallet
        .prepare_withdraw(&bob.spend, (2, quote(290)), &recipient(), &terms(&pool, 5))
        .expect("withdrawal is funded");
    spend(&mut pool, withdraw);
    bob.sync(&pool);
    assert_eq!((bob.balance(1), bob.balance(2)), (120, 0));
    let consolidation = alice
        .wallet
        .prepare_consolidation(&alice.spend, (1, 330), &terms(&pool, 0))
        .expect("funded");
    assert!(consolidation.is_none());
    deposit(&alice, &mut pool, 1, 5);
    alice.sync(&pool);
    let blocked = alice
        .wallet
        .prepare_withdraw(&alice.spend, (1, 335), &recipient(), &terms(&pool, 1));
    assert_eq!(blocked.err(), Some(RequestError::NeedsConsolidation { transfers: 1 }));
    let merge = alice
        .wallet
        .prepare_consolidation(&alice.spend, (1, 335), &terms(&pool, 0))
        .expect("funded")
        .expect("needs a merge");
    spend(&mut pool, merge);
    alice.sync(&pool);
    assert!(matches!(
        alice.wallet.select(1, 335, &Intent::New),
        Ok(Selection::Pair(_))
    ));
    let all = alice
        .wallet
        .prepare_withdraw(&alice.spend, (1, 335), &recipient(), &terms(&pool, 1))
        .expect("funded after the merge");
    spend(&mut pool, all);
    alice.sync(&pool);
    assert_eq!(alice.balance(1), 0);
    let sent = HistoryKind::Sent {
        asset: 1,
        amount: 420,
        recipient: recipient_prefix(bob_address.id()),
    };
    let alice_kinds = alice.kinds();
    assert_eq!(alice_kinds.len(), 7);
    assert_eq!(alice_kinds[3], sent);
    assert!(matches!(alice_kinds[5], HistoryKind::Consolidated { asset: 1, .. }));
    let bob_kinds = bob.kinds();
    let HistoryKind::Received { amount: 420, memo, .. } = &bob_kinds[0] else {
        panic!("first entry is not the payment");
    };
    assert_eq!(memo_to_text(memo), "rent \u{fffd}");
    assert!(matches!(bob_kinds[1], HistoryKind::Swapped { fee: 10, .. }));
    assert!(matches!(bob_kinds[2], HistoryKind::Withdrawn { fee: 5, .. }));
    bob.sync(&pool);
    assert_recovers(&alice, &pool);
    assert_recovers(&bob, &pool);
    assert_eq!(bob.wallet.anonymity_upper_bound(1), 4);
    assert_eq!(bob.wallet.anonymity_upper_bound(2), 1);
    assert_eq!(bob.wallet.anonymity_upper_bound(3), 0);
    view_only(&alice, &pool);
    front_running();
    repeated_commitment();
    blindings_are_fresh();
    gap_limit();
    reservations();
    requests();
    format!("{} pool events, {} leaves", pool.events.len(), pool.next_index())
}

fn view_only(owner: &Person, pool: &SimulatedPool) {
    let context = context(1);
    let text = owner.wallet.viewing().to_text(&context);
    let viewing = ViewingKey::from_text(&text, &context).expect("viewing key text");
    let mut watcher = Wallet::new(context, viewing);
    watcher.apply(&pool.batch(0)).expect("pool state is consistent");
    assert_eq!(snapshot(&watcher), snapshot(&owner.wallet));
}

fn front_running() {
    let mut pool = SimulatedPool::new();
    let mut person = Person::new(10);
    let first = person.wallet.prepare_deposit(1, 90).expect("deposit is valid");
    pool.deposit(&first.call).expect("copied deposit lands first");
    assert_eq!(pool.deposit(&first.call), Err(PoolError::Duplicate));
    person.sync(&pool);
    assert_eq!(person.balance(1), 90);
    let second = person.wallet.prepare_deposit(1, 90).expect("deposit is valid");
    assert_ne!(second.call.inner, first.call.inner);
    pool.deposit(&second.call).expect("retry is accepted");
    pool.ledger += 1;
    person.sync(&pool);
    let sold = 50;
    let swap = person
        .wallet
        .prepare_swap(&person.spend, (1, sold), &order(2, 1), &terms(&pool, 0))
        .expect("swap is funded");
    let call = prove(swap);
    let SpendCall::Swap { order: sent, .. } = &call else {
        panic!("not a swap");
    };
    let copied = DepositCall {
        asset: 2,
        amount: Amount(quote(sold)),
        inner: sent.inner_out,
    };
    pool.deposit(&copied).expect("copied output lands first");
    person.sync(&pool);
    assert_eq!(person.balance(2), u128::from(quote(sold)));
    let retry = person
        .wallet
        .prepare_swap(&person.spend, (1, sold), &order(2, 1), &terms(&pool, 0))
        .expect("swap is funded");
    let SpendCall::Swap { order: retried, .. } = retry.call_without_proof() else {
        panic!("not a swap");
    };
    assert_ne!(retried.inner_out, sent.inner_out);
    pool.spend(&call).expect("a repeated swap output is accepted");
    pool.ledger += 1;
    person.sync(&pool);
    assert_eq!(person.balance(2), u128::from(quote(sold)));
    assert_eq!(person.balance(1), 180 - u128::from(sold));
    assert_recovers(&person, &pool);
    assert_eq!(pool.deposit(&copied), Err(PoolError::Duplicate));
}

fn copy_inner(swap: &UnprovenSpend, inner_out: Hex32) -> SpendCall {
    let mut call = swap.call_without_proof().clone();
    if let SpendCall::Swap { order, .. } = &mut call {
        order.inner_out = inner_out;
    }
    let mut statement = swap.statement().clone();
    statement.binding = client::request::binding(&context(1), &call).expect("call is well formed");
    call.spend_mut().proof = HexBytes(StubProver.prove(&statement, swap.witness()).expect("relation holds"));
    call
}

fn repeated_commitment() {
    let mut pool = SimulatedPool::new();
    let (mut person, mut stranger) = (Person::new(12), Person::new(13));
    for (owner, amount) in [(&person, 50), (&stranger, 50)] {
        deposit(owner, &mut pool, 1, amount);
    }
    person.sync(&pool);
    stranger.sync(&pool);
    let own = person
        .wallet
        .prepare_swap(&person.spend, (1, 50), &order(2, 1), &terms(&pool, 0))
        .expect("funded");
    let SpendCall::Swap { order: sent, .. } = own.call_without_proof().clone() else {
        panic!("not a swap");
    };
    spend(&mut pool, own);
    let copy = stranger
        .wallet
        .prepare_swap(&stranger.spend, (1, 50), &order(2, 1), &terms(&pool, 0))
        .expect("funded");
    pool.spend(&copy_inner(&copy, sent.inner_out))
        .expect("copied swap output is accepted");
    pool.ledger += 1;
    let copies = (0..pool.next_index())
        .filter(|leaf| pool.leaf(*leaf) == pool.leaf(4))
        .count();
    assert_eq!(copies, 2);
    person.sync(&pool);
    assert_eq!(person.balance(2), u128::from(quote(50)));
    assert_eq!(person.wallet.notes().iter().filter(|note| note.asset == 2).count(), 1);
    assert_recovers(&person, &pool);
    let everything = person
        .wallet
        .prepare_withdraw(&person.spend, (2, quote(50)), &recipient(), &terms(&pool, 0))
        .expect("one note is spendable");
    spend(&mut pool, everything);
    person.sync(&pool);
    assert_eq!(person.balance(2), 0);
    assert_recovers(&person, &pool);
}

fn blindings_are_fresh() {
    let mut pool = SimulatedPool::new();
    let mut person = Person::new(14);
    for amount in [60, 70] {
        deposit(&person, &mut pool, 1, amount);
        person.sync(&pool);
    }
    for (sold, expected) in [(120, 2), (50, 6)] {
        let mut firsts = BTreeSet::new();
        let mut inners = BTreeSet::new();
        let mut reserved = Vec::new();
        let mut intent = Intent::New;
        for attempt in 0..expected {
            let terms = Terms {
                intent,
                ..terms(&pool, 0)
            };
            let swap = person
                .wallet
                .prepare_swap(&person.spend, (1, sold - attempt), &order(2, 1), &terms)
                .expect("funded");
            let call = prove(swap);
            assert!(pool.check(&call).is_ok());
            let SpendCall::Swap { order, spend } = &call else {
                panic!("not a swap");
            };
            assert!(firsts.insert(spend.nullifiers[0]));
            assert!(inners.insert(order.inner_out));
            let kept = person.wallet.reserve_spend(&call).expect("notes are free");
            intent = Intent::Retry { id: kept.id };
            reserved.push(kept);
        }
        assert!(reserved.iter().all(|attempt| attempt.id == reserved[0].id));
        for attempt in &reserved {
            person.wallet.discard_unsent(attempt);
        }
    }
    let funds = (1, 120);
    let blocked = person
        .wallet
        .prepare_swap(&person.spend, funds, &order(2, 1), &terms(&pool, 0));
    assert_eq!(blocked.err(), Some(RequestError::NeedsConsolidation { transfers: 1 }));
    let refresh = person
        .wallet
        .prepare_consolidation(&person.spend, funds, &terms(&pool, 0))
        .expect("refresh is valid")
        .expect("refresh is needed");
    spend(&mut pool, refresh);
    person.sync(&pool);
    let swap = person
        .wallet
        .prepare_swap(&person.spend, (1, 40), &order(2, 1), &terms(&pool, 0))
        .expect("funded");
    spend(&mut pool, swap);
    person.sync(&pool);
    assert_eq!(person.balance(1), 90);
    assert_eq!(person.balance(2), u128::from(quote(40)));
    assert_recovers(&person, &pool);
}

fn gap_limit() {
    let mut pool = SimulatedPool::new();
    let mut person = Person::new(4);
    let mut landed = 0u32;
    for _ in 0..2 {
        let first = person.wallet.next_deposit();
        for _ in 1..DEPOSIT_GAP_LIMIT {
            let skipped = person.wallet.prepare_deposit(1, 7).expect("within the gap");
            person.wallet.reserve_deposit(skipped.counter, pool.ledger + EXPIRY);
        }
        let last = person.wallet.prepare_deposit(1, 7).expect("within the gap").counter;
        assert!((first..first + DEPOSIT_GAP_LIMIT).contains(&last));
        deposit(&person, &mut pool, 1, 7);
        person.sync(&pool);
        landed += 1;
        assert_eq!(person.wallet.next_deposit(), last + 1);
        assert_eq!(person.balance(1), u128::from(landed) * 7);
        pool.ledger += EXPIRY + 1;
        person.sync(&pool);
    }
    assert_recovers(&person, &pool);
    for _ in 0..DEPOSIT_GAP_LIMIT {
        let skipped = person.wallet.prepare_deposit(1, 7).expect("within the gap");
        person.wallet.reserve_deposit(skipped.counter, pool.ledger + EXPIRY);
    }
    assert_eq!(
        person.wallet.prepare_deposit(1, 7),
        Err(RequestError::TooManyPendingDeposits)
    );
    pool.ledger += EXPIRY + 1;
    person.sync(&pool);
    assert!(person.wallet.pending().deposits.is_empty());
    assert!(person.wallet.prepare_deposit(1, 7).is_ok());
}

fn reservations() {
    let mut pool = SimulatedPool::new();
    let mut person = Person::new(5);
    deposit(&person, &mut pool, 1, 50);
    person.sync(&pool);
    let attempt = person
        .wallet
        .prepare_withdraw(&person.spend, (1, 20), &recipient(), &terms(&pool, 1))
        .expect("funded");
    let reserved = person
        .wallet
        .reserve_spend(attempt.call_without_proof())
        .expect("notes are free");
    assert_eq!(person.wallet.pending().spends, [reserved]);
    assert_eq!(person.wallet.balances()[0].available, 0);
    assert_eq!(person.wallet.balances()[0].pending, 50);
    let blocked = |intent: Intent| {
        let terms = Terms {
            intent,
            ..terms(&pool, 1)
        };
        let request = person
            .wallet
            .prepare_withdraw(&person.spend, (1, 20), &recipient(), &terms);
        request.err()
    };
    assert!(matches!(blocked(Intent::New), Some(RequestError::Unresolved { id, .. }) if id == reserved.id));
    assert_eq!(
        blocked(Intent::Separate),
        Some(RequestError::Insufficient { available: 0 })
    );
    assert_eq!(blocked(Intent::Retry { id: reserved.id }), None);
    let saved = serde_json::to_string(person.wallet.pending()).expect("pending serializes");
    let mut reopened = Person::new(5);
    reopened.sync(&pool);
    reopened
        .wallet
        .restore_pending(serde_json::from_str(&saved).expect("pending deserializes"));
    assert_eq!(reopened.wallet.balances(), person.wallet.balances());
    pool.ledger += EXPIRY + 1;
    person.sync(&pool);
    assert_eq!(person.wallet.balances()[0].available, 50);
    assert_eq!(pool.spend(&prove(attempt)), Err(PoolError::Expired));
}

fn requests() {
    let mut pool = SimulatedPool::new();
    let mut person = Person::new(6);
    deposit(&person, &mut pool, 1, u64::MAX / 2);
    person.sync(&pool);
    let stranger = Person::new(7);
    let (wallet, key) = (&person.wallet, &person.spend);
    let good = terms(&pool, 1);
    let withdraw = |key: &SpendKey, funds: (u32, u64), to: &str, terms: &Terms| {
        let to = StellarAddress::parse(to).expect("address");
        wallet.prepare_withdraw(key, funds, &to, terms).err()
    };
    assert_eq!(withdraw(key, (1, 5), RECIPIENT, &good), None);
    assert_eq!(withdraw(key, (1, 0), RECIPIENT, &good), Some(RequestError::ZeroAmount));
    assert_eq!(withdraw(key, (1, 1), RECIPIENT, &good), Some(RequestError::FeeTooHigh));
    assert_eq!(
        withdraw(key, (0, 5), RECIPIENT, &good),
        Some(RequestError::InvalidAsset)
    );
    assert_eq!(
        withdraw(key, (u32::MAX, 5), RECIPIENT, &good),
        Some(RequestError::InvalidAsset)
    );
    assert_eq!(withdraw(key, (1, 5), POOL, &good), Some(RequestError::InvalidRecipient));
    assert_eq!(
        withdraw(&stranger.spend, (1, 5), RECIPIENT, &good),
        Some(RequestError::WrongSpendKey)
    );
    let expired = Terms {
        expiry_ledger: 0,
        ..good
    };
    assert_eq!(withdraw(key, (1, 5), RECIPIENT, &expired), Some(RequestError::Expired));
    let distant = |ledgers: u32| Terms {
        expiry_ledger: wallet.ledger() + ledgers,
        ..good
    };
    assert_eq!(withdraw(key, (1, 5), RECIPIENT, &distant(MAXIMUM_EXPIRY_LEDGERS)), None);
    assert_eq!(
        withdraw(key, (1, 5), RECIPIENT, &distant(MAXIMUM_EXPIRY_LEDGERS + 1)),
        Some(RequestError::ExpiryTooFar)
    );
    let swap = |order: &SwapOrder| wallet.prepare_swap(key, (1, 5), order, &good).err();
    assert_eq!(swap(&order(1, 1)), Some(RequestError::SameAsset));
    assert_eq!(swap(&order(2, 0)), Some(RequestError::ZeroMinimum));
    assert_eq!(swap(&order(0, 1)), Some(RequestError::InvalidAsset));
    assert_eq!(wallet.prepare_deposit(1, 0), Err(RequestError::ZeroAmount));
}

type CallEdit = fn(&mut SpendCall);

fn assert_tampered(pool: &SimulatedPool, call: &SpendCall, edits: &[CallEdit]) -> usize {
    assert!(pool.check(call).is_ok());
    for (index, edit) in edits.iter().enumerate() {
        let mut changed = call.clone();
        edit(&mut changed);
        assert_ne!(&changed, call, "edit {index}");
        assert!(pool.check(&changed).is_err(), "edit {index} was accepted");
    }
    edits.len()
}

const SPEND_EDITS: [CallEdit; 13] = [
    |call| call.spend_mut().proof.0[0] ^= 1,
    |call| call.spend_mut().proof.0.clear(),
    |call| call.spend_mut().root.0[0] ^= 1,
    |call| call.spend_mut().nullifiers[0].0[0] ^= 1,
    |call| call.spend_mut().nullifiers[1].0[0] ^= 1,
    |call| call.spend_mut().nullifiers.swap(0, 1),
    |call| call.spend_mut().commitments[0].0[0] ^= 1,
    |call| call.spend_mut().commitments.swap(0, 1),
    |call| call.spend_mut().withdrawal.0 += 1,
    |call| call.spend_mut().asset += 1,
    |call| call.spend_mut().expiry_ledger += 1,
    |call| call.spend_mut().relayer = RECIPIENT.to_owned(),
    |call| call.spend_mut().fee.0 += 1,
];

const TRANSFER_EDITS: [CallEdit; 3] = [
    |call| {
        if let SpendCall::Transfer { envelopes, .. } = call {
            envelopes.swap(0, 1);
        }
    },
    |call| {
        if let SpendCall::Transfer { envelopes, .. } = call {
            envelopes[0].0[700] ^= 1;
        }
    },
    |call| {
        if let SpendCall::Transfer { envelopes, .. } = call {
            envelopes[1].0.push(0);
        }
    },
];

const WITHDRAW_EDITS: [CallEdit; 1] = [|call| {
    if let SpendCall::Withdraw { recipient, .. } = call {
        *recipient = RELAYER.to_owned();
    }
}];

const SWAP_EDITS: [CallEdit; 6] = [
    |call| {
        if let SpendCall::Swap { order, .. } = call {
            order.adapter = VERIFIER.to_owned();
        }
    },
    |call| {
        if let SpendCall::Swap { order, .. } = call {
            order.asset_out = ASSETS;
        }
    },
    |call| {
        if let SpendCall::Swap { order, .. } = call {
            order.minimum_out = Amount(1);
        }
    },
    |call| {
        if let SpendCall::Swap { order, .. } = call {
            order.inner_out.0[0] ^= 1;
        }
    },
    |call| {
        if let SpendCall::Swap { order, .. } = call {
            order.route.0.push(0);
        }
    },
    |call| {
        if let SpendCall::Swap { spend, .. } = call {
            *call = SpendCall::Withdraw {
                spend: spend.clone(),
                recipient: OTHER_POOL.to_owned(),
            };
        }
    },
];

type BatchEdit = fn(&mut Batch);

pub fn body(batch: &mut Batch, index: usize) -> &mut EventBody {
    &mut batch.events[index].body
}

const BATCH_EDITS: [(&str, BatchEdit); 17] = [
    ("root", |batch| batch.root.0[0] ^= 1),
    ("next index", |batch| batch.next_index += 1),
    ("batch ledger", |batch| batch.ledger = 0),
    ("first leaf", |batch| batch.events[1].first_leaf += 1),
    ("huge leaf", |batch| batch.events[1].first_leaf = u32::MAX),
    ("event ledger", |batch| batch.events[1].ledger = u32::MAX),
    ("missing event", |batch| {
        batch.events.remove(1);
    }),
    ("missing last event", |batch| {
        batch.events.pop();
    }),
    ("reordered events", |batch| batch.events.swap(0, 1)),
    ("repeated event", |batch| {
        let first: PoolEvent = batch.events[0].clone();
        batch.events.insert(0, first);
    }),
    ("deposit amount", |batch| {
        if let EventBody::Deposit { amount, .. } = body(batch, 0) {
            amount.0 += 1;
        }
    }),
    ("deposit asset", |batch| {
        if let EventBody::Deposit { asset, .. } = body(batch, 0) {
            *asset += 1;
        }
    }),
    ("deposit inner", |batch| {
        if let EventBody::Deposit { inner, .. } = body(batch, 0) {
            inner.0 = [0xff; 32];
        }
    }),
    ("deposit commitment", |batch| {
        if let EventBody::Deposit { commitment, .. } = body(batch, 0) {
            commitment.0[0] ^= 1;
        }
    }),
    ("transfer commitment", |batch| {
        if let EventBody::Transfer { commitments, .. } = body(batch, 1) {
            commitments[0].0[0] ^= 1;
        }
    }),
    ("swap output", |batch| {
        if let EventBody::Swap { got, .. } = body(batch, 2) {
            got.0 += 1;
        }
    }),
    ("swap asset", |batch| {
        if let EventBody::Swap { asset_out, .. } = body(batch, 2) {
            *asset_out += 1;
        }
    }),
];

pub fn tampering() -> String {
    let mut pool = SimulatedPool::new();
    let mut person = Person::new(8);
    let other = Person::new(9);
    deposit(&person, &mut pool, 1, 1_000);
    person.sync(&pool);
    let memo = [0; 36];
    let transfer = prove(
        person
            .wallet
            .prepare_transfer(&person.spend, other.wallet.address(), (1, 400), &memo, &terms(&pool, 0))
            .expect("funded"),
    );
    let mut edits =
        assert_tampered(&pool, &transfer, &SPEND_EDITS) + assert_tampered(&pool, &transfer, &TRANSFER_EDITS);
    pool.spend(&transfer).expect("transfer is accepted");
    assert_eq!(pool.spend(&transfer), Err(PoolError::Spent));
    person.sync(&pool);
    let withdraw = prove(
        person
            .wallet
            .prepare_withdraw(&person.spend, (1, 100), &recipient(), &terms(&pool, 1))
            .expect("funded"),
    );
    edits += assert_tampered(&pool, &withdraw, &SPEND_EDITS) + assert_tampered(&pool, &withdraw, &WITHDRAW_EDITS);
    let swap = prove(
        person
            .wallet
            .prepare_swap(&person.spend, (1, 100), &order(2, 100), &terms(&pool, 1))
            .expect("funded"),
    );
    edits += assert_tampered(&pool, &swap, &SPEND_EDITS) + assert_tampered(&pool, &swap, &SWAP_EDITS);
    pool.spend(&swap).expect("swap is accepted");
    let good = pool.batch(0);
    let fresh = snapshot(&Person::new(8).wallet);
    for (name, edit) in BATCH_EDITS {
        let mut changed = good.clone();
        edit(&mut changed);
        assert_ne!(changed, good, "{name}");
        let mut target = Person::new(8);
        let result: Result<(), SyncError> = target.wallet.apply(&changed);
        assert!(result.is_err(), "{name} was accepted");
        assert_eq!(snapshot(&target.wallet), fresh, "{name} changed the wallet");
        target.wallet.apply(&good).expect("wallet still syncs");
    }
    hidden_payment(&good, &other);
    format!(
        "{edits} call edits rejected, {} batch edits rejected without state change",
        BATCH_EDITS.len()
    )
}

fn hidden_payment(good: &Batch, other: &Person) {
    let mut changed = good.clone();
    if let EventBody::Transfer { envelopes, .. } = body(&mut changed, 1) {
        *envelopes = [HexBytes(vec![0; 1217]), HexBytes(Vec::new())];
    }
    let mut target = Person {
        wallet: Wallet::new(context(1), other.wallet.viewing().clone()),
        seed: other.seed.clone(),
        spend: other.spend.clone(),
    };
    target.wallet.apply(&changed).expect("envelopes are outside the root");
    assert!(target.wallet.notes().is_empty());
    let mut owner = Person::new(8);
    owner.wallet.apply(&changed).expect("envelopes are outside the root");
    assert!(matches!(
        owner.kinds()[1],
        HistoryKind::Unresolved { asset: 1, spent: 1_000 }
    ));
}

pub fn random_operations() -> String {
    let mut random = StdRng::seed_from_u64(7);
    let mut pool = SimulatedPool::new();
    let mut people: Vec<Person> = (0..PEOPLE).map(|index| Person::new(20 + index as u8)).collect();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for _ in 0..RANDOM_OPERATIONS {
        let actor = random.next_u32() as usize % PEOPLE;
        let target = random.next_u32() as usize % PEOPLE;
        let asset = 1 + random.next_u32() % ASSETS;
        let person = &people[actor];
        let funds = person.balance(asset);
        let amount = u64::try_from(funds).expect("small balances");
        let amount = if amount < 3 {
            0
        } else {
            2 + random.next_u64() % (amount - 1)
        };
        let fee = random.next_u64() % 2;
        let (name, prepared) = match random.next_u32() % 5 {
            _ if amount == 0 => ("deposit", None),
            0 | 1 => ("deposit", None),
            2 => (
                "transfer",
                Some(person.wallet.prepare_transfer(
                    &person.spend,
                    people[target].wallet.address(),
                    (asset, amount),
                    &[0; 36],
                    &terms(&pool, 0),
                )),
            ),
            3 => (
                "withdraw",
                Some(
                    person
                        .wallet
                        .prepare_withdraw(&person.spend, (asset, amount), &recipient(), &terms(&pool, fee)),
                ),
            ),
            _ => (
                "swap",
                Some(person.wallet.prepare_swap(
                    &person.spend,
                    (asset, amount.max(4)),
                    &order(1 + asset % ASSETS, 1),
                    &terms(&pool, fee),
                )),
            ),
        };
        let name = match prepared {
            None => {
                deposit(person, &mut pool, asset, 1 + random.next_u64() % 1_000_000);
                name
            }
            Some(Ok(unproven)) => {
                spend(&mut pool, unproven);
                name
            }
            Some(Err(RequestError::NeedsConsolidation { .. })) => {
                let merge = person
                    .wallet
                    .prepare_consolidation(&person.spend, (asset, amount.max(4)), &terms(&pool, 0))
                    .expect("funded")
                    .expect("needs a merge");
                spend(&mut pool, merge);
                "consolidation"
            }
            Some(Err(RequestError::Insufficient { .. })) => "insufficient",
            Some(Err(error)) => panic!("{name}: {error}"),
        };
        *counts.entry(name).or_default() += 1;
        if !random.next_u32().is_multiple_of(4) {
            people[target].sync(&pool);
        }
        people[actor].sync(&pool);
    }
    for person in &mut people {
        person.sync(&pool);
    }
    for asset in 1..=ASSETS {
        let total: u128 = people.iter().map(|person| person.balance(asset)).sum();
        assert_eq!(total, u128::from(pool.held(asset)), "asset {asset}");
    }
    for person in &people {
        assert!(
            !person
                .kinds()
                .iter()
                .any(|kind| matches!(kind, HistoryKind::Unresolved { .. }))
        );
        assert_recovers(person, &pool);
    }
    format!("{counts:?}, balances equal pool holdings, every wallet recovers")
}

pub fn browser_fixture() -> serde_json::Value {
    let mut pool = SimulatedPool::new();
    let (mut sender, receiver) = (Person::new(30), Person::new(31));
    for amount in [100, 250, 400] {
        deposit(&sender, &mut pool, 1, amount);
        sender.sync(&pool);
    }
    let memo = memo_from_text("hello").expect("memo fits");
    let transfer = sender
        .wallet
        .prepare_transfer(
            &sender.spend,
            receiver.wallet.address(),
            (1, 420),
            &memo,
            &terms(&pool, 0),
        )
        .expect("funded");
    spend(&mut pool, transfer);
    sender.sync(&pool);
    let swap = sender
        .wallet
        .prepare_swap(&sender.spend, (1, 200), &order(2, 1), &terms(&pool, 1))
        .expect("funded");
    spend(&mut pool, swap);
    sender.sync(&pool);
    let context = context(1);
    let balances: Vec<_> = sender
        .wallet
        .balances()
        .iter()
        .map(|balance| serde_json::json!({"asset": balance.asset, "available": balance.available.to_string(), "pending": "0"}))
        .collect();
    serde_json::json!({
        "config": {
            "network_id": encode_hex(&context.network),
            "pool": context.pool.to_string(),
            "verifier": context.verifier.to_string(),
        },
        "seed": *sender.seed.to_text(),
        "address": sender.wallet.address().to_text(),
        "address_id": encode_hex(sender.wallet.address().id()),
        "viewing_key": *sender.wallet.viewing().to_text(&context),
        "receiver": receiver.wallet.address().to_text(),
        "receiver_seed": *receiver.seed.to_text(),
        "batch": pool.batch(0),
        "balances": balances,
        "other_config": {
            "network_id": encode_hex(&context.network),
            "pool": OTHER_POOL,
            "verifier": context.verifier.to_string(),
        },
        "relayer": RELAYER,
        "recipient": RECIPIENT,
        "adapter": ADAPTER,
    })
}

pub fn real_proofs() -> String {
    let mut pool = SimulatedPool::new();
    let mut person = Person::new(40);
    for amount in [100, 250] {
        deposit(&person, &mut pool, 1, amount);
        person.sync(&pool);
    }
    let (wallet, key, terms) = (&person.wallet, &person.spend, terms(&pool, 1));
    let free = Terms { fee: 0, ..terms };
    let to_self = |amount| wallet.prepare_transfer(key, wallet.address(), (1, amount), &[0; 36], &free);
    let requests = [
        to_self(300).expect("two inputs"),
        to_self(100).expect("one input and a dummy"),
        wallet
            .prepare_withdraw(key, (1, 200), &recipient(), &terms)
            .expect("funded"),
        wallet
            .prepare_swap(key, (1, 350), &order(2, 1), &terms)
            .expect("funded"),
    ];
    let [first, second, ..] = &requests;
    assert!(SpendProver.prove(first.statement(), second.witness()).is_err());
    let mut sizes = Vec::new();
    for request in requests {
        let statement = request.statement().clone();
        let call = request.prove(&SpendProver).expect("proof");
        assert_eq!(call.spend().withdrawal.0, statement.withdrawal);
        assert_eq!(client::request::binding(wallet.context(), &call), Ok(statement.binding));
        sizes.push(call.spend().proof.0.len());
    }
    format!("4 self-verified proofs of {sizes:?} bytes, mismatched witness refused")
}
