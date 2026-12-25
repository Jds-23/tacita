use std::collections::BTreeSet;

use api::encoding::{Hex32, HexBytes};
use api::pool::{EventBody, SpendCall};
use client::address::{Address, AddressError};
use client::context::StellarAddress;
use client::keys::Keys;
use client::pending::{Hold, Intent, MAXIMUM_EXPIRY_LEDGERS, Pending, PendingSpend, SpendStatus};
use client::request::{RequestError, Terms, UnprovenSpend};
use client::wallet::{Batch, SyncError, Wallet};

use crate::pool::{PoolError, RECIPIENT, SimulatedPool, context};
use crate::scenario::{EXPIRY, Person, assert_recovers, body, deposit, prove, recipient, spend, terms};

const PAID: u64 = 60;
const REFUSALS: usize = 6;
const DEVICES: usize = 64;
const DISTINCT_DEVICES: usize = 32;
const FIRST_ADDRESS_CHARACTERS: usize = 1675;

fn with(pool: &SimulatedPool, intent: Intent) -> Terms {
    Terms {
        intent,
        ..terms(pool, 0)
    }
}

fn pay(from: &Person, to: &Address, amount: u64, terms: &Terms) -> Result<UnprovenSpend, RequestError> {
    from.wallet
        .prepare_transfer(&from.spend, to, (1, amount), &[0; 36], terms)
}

fn reserve(person: &mut Person, request: UnprovenSpend) -> (SpendCall, PendingSpend) {
    let call = prove(request);
    let reserved = person.wallet.reserve_spend(&call).expect("notes are free");
    (call, reserved)
}

fn refused() -> (SimulatedPool, Person, Person, SpendCall, PendingSpend) {
    let mut pool = SimulatedPool::new();
    let (mut alice, bob) = (Person::new(1), Person::new(2));
    deposit(&alice, &mut pool, 1, 100);
    alice.sync(&pool);
    let request = pay(&alice, bob.wallet.address(), PAID, &terms(&pool, 0)).expect("funded");
    let (call, reserved) = reserve(&mut alice, request);
    deposit(&alice, &mut pool, 1, 70);
    alice.sync(&pool);
    assert_eq!(
        alice.wallet.status(&reserved),
        SpendStatus::Unresolved {
            expiry_ledger: reserved.expiry_ledger
        }
    );
    (pool, alice, bob, call, reserved)
}

fn only_one_attempt_lands() {
    for is_first_executed in [true, false] {
        let (mut pool, mut alice, mut bob, first, kept) = refused();
        let again = pay(&alice, bob.wallet.address(), PAID, &terms(&pool, 0));
        assert!(matches!(again.err(), Some(RequestError::Unresolved { id, .. }) if id == kept.id));
        let retry = with(&pool, Intent::Retry { id: kept.id });
        let request = pay(&alice, bob.wallet.address(), PAID, &retry).expect("the same note pays");
        let (second, retried) = reserve(&mut alice, request);
        assert_eq!(retried.id, kept.id);
        assert!(second.spend().nullifiers.contains(&kept.id) && first.spend().nullifiers.contains(&kept.id));
        let (executed, blocked) = if is_first_executed {
            ((&first, kept), (&second, retried))
        } else {
            ((&second, retried), (&first, kept))
        };
        pool.spend(executed.0).expect("one attempt lands");
        pool.ledger += 1;
        assert_eq!(pool.spend(blocked.0), Err(PoolError::Spent));
        alice.sync(&pool);
        bob.sync(&pool);
        assert_eq!((alice.balance(1), bob.balance(1)), (110, u128::from(PAID)));
        let SpendStatus::Confirmed(landing) = alice.wallet.status(&executed.1) else {
            panic!("the landed attempt is not confirmed");
        };
        assert_eq!(landing.transaction, pool.events.last().expect("event").transaction);
        assert_eq!(alice.wallet.status(&blocked.1), SpendStatus::Replaced);
        assert!(alice.wallet.pending().spends.is_empty());
        assert!(pay(&alice, bob.wallet.address(), 5, &terms(&pool, 0)).is_ok());
        assert_recovers(&alice, &pool);
    }
}

fn attempts_share_one_status() {
    let short = |pool: &SimulatedPool, id| Terms {
        expiry_ledger: pool.ledger + EXPIRY / 2,
        ..with(pool, Intent::Retry { id })
    };
    for is_first_executed in [true, false] {
        let (mut pool, mut alice, bob, first, kept) = refused();
        let request = pay(&alice, bob.wallet.address(), PAID, &short(&pool, kept.id)).expect("the same note pays");
        let (_, retried) = reserve(&mut alice, request);
        assert!(retried.expiry_ledger < kept.expiry_ledger);
        if is_first_executed {
            pool.spend(&first).expect("the first attempt lands");
        }
        pool.ledger = retried.expiry_ledger + 1;
        alice.sync(&pool);
        let status = alice.wallet.status(&retried);
        let next = status.next_intent(retried.id, Intent::Separate);
        if is_first_executed {
            assert_eq!((status, next), (SpendStatus::Replaced, None));
            let settled = alice.wallet.settlement(&[kept, retried]);
            assert!(matches!(settled, Some(SpendStatus::Confirmed(_))));
            assert_eq!(
                settled.and_then(|status| status.next_intent(kept.id, Intent::New)),
                None
            );
            continue;
        }
        let expiry_ledger = kept.expiry_ledger;
        assert_eq!(status, SpendStatus::Unresolved { expiry_ledger });
        assert_eq!(next, Some(Intent::Retry { id: kept.id }));
        pool.ledger = expiry_ledger + 1;
        alice.sync(&pool);
        for attempt in [kept, retried] {
            let status = alice.wallet.status(&attempt);
            assert_eq!(status, SpendStatus::Expired);
            assert_eq!(status.next_intent(attempt.id, Intent::New), Some(Intent::New));
        }
    }
}

fn separate_payment_keeps_reserved_notes_apart() {
    let (mut pool, mut alice, mut bob, first, kept) = refused();
    let separate = with(&pool, Intent::Separate);
    assert_eq!(
        pay(&alice, bob.wallet.address(), 80, &separate).err(),
        Some(RequestError::Insufficient { available: 70 })
    );
    let request = pay(&alice, bob.wallet.address(), PAID, &separate).expect("another note pays");
    assert!(!request.call_without_proof().spend().nullifiers.contains(&kept.id));
    let (second, other) = reserve(&mut alice, request);
    assert_ne!(other.id, kept.id);
    pool.spend(&first).expect("first payment");
    pool.spend(&second).expect("second payment");
    pool.ledger += 1;
    bob.sync(&pool);
    assert_eq!(bob.balance(1), u128::from(2 * PAID));
}

fn reservations_survive_restarts() {
    let (mut pool, alice, bob, first, kept) = refused();
    let saved = serde_json::to_string(alice.wallet.pending()).expect("pending serializes");
    let read = || serde_json::from_str::<Pending>(&saved).expect("pending deserializes");
    let mut early = Person::new(1);
    early.wallet.restore_pending(read());
    early.sync(&pool);
    let mut late = Person::new(1);
    late.sync(&pool);
    late.wallet.restore_pending(read());
    for person in [&early, &late] {
        assert_eq!(person.wallet.pending(), alice.wallet.pending());
        let again = pay(person, bob.wallet.address(), PAID, &terms(&pool, 0));
        assert!(matches!(again.err(), Some(RequestError::Unresolved { .. })));
    }
    pool.ledger = kept.expiry_ledger;
    early.sync(&pool);
    assert_eq!(early.wallet.unresolved().count(), 1);
    pool.ledger += 1;
    early.sync(&pool);
    assert_eq!(early.wallet.status(&kept), SpendStatus::Expired);
    assert_eq!(pool.spend(&first), Err(PoolError::Expired));
    assert!(pay(&early, bob.wallet.address(), PAID, &terms(&pool, 0)).is_ok());
}

fn restored_wallet_waits() {
    let (mut pool, _, bob, _, _) = refused();
    let mut restored = Person::new(1);
    restored.wallet.apply(&pool.batch(0)).expect("cached events");
    restored.wallet.mark_restored();
    pool.ledger += 1_000;
    let pay_now = |person: &Person, pool: &SimulatedPool, intent| {
        pay(person, bob.wallet.address(), PAID, &with(pool, intent)).err()
    };
    restored.sync(&pool);
    let until = pool.ledger + MAXIMUM_EXPIRY_LEDGERS;
    assert_eq!(restored.wallet.pending().hold, Hold::Until { ledger: until });
    assert_eq!(
        pay_now(&restored, &pool, Intent::New),
        Some(RequestError::Restored {
            expiry_ledger: until,
            ledger: pool.ledger
        })
    );
    assert_eq!(pay_now(&restored, &pool, Intent::Separate), None);
    pool.ledger = until;
    restored.sync(&pool);
    assert!(pay_now(&restored, &pool, Intent::New).is_some());
    pool.ledger += 1;
    restored.sync(&pool);
    assert_eq!(pay_now(&restored, &pool, Intent::New), None);
}

fn overlapping_requests() {
    let mut pool = SimulatedPool::new();
    let (mut alice, bob) = (Person::new(1), Person::new(2));
    for amount in [40, 50] {
        deposit(&alice, &mut pool, 1, amount);
        alice.sync(&pool);
    }
    let both = pay(&alice, bob.wallet.address(), 85, &terms(&pool, 0)).expect("funded");
    let singles = [30, 45].map(|amount| {
        let request = pay(&alice, bob.wallet.address(), amount, &terms(&pool, 0)).expect("funded");
        prove(request)
    });
    let (_, kept) = reserve(&mut alice, both);
    let accepted = singles
        .iter()
        .filter(|call| match alice.wallet.reserve_spend(call) {
            Ok(reserved) => {
                assert!(reserved.id == kept.id && reserved.nullifiers.contains(&kept.id));
                true
            }
            Err(error) => {
                assert_eq!(error, RequestError::NotesReserved);
                false
            }
        })
        .count();
    assert_eq!(accepted, 1);
}

fn refused_merges() {
    for is_retried in [false, true] {
        let mut pool = SimulatedPool::new();
        let mut alice = Person::new(1);
        for _ in 0..3 {
            deposit(&alice, &mut pool, 1, 40);
            alice.sync(&pool);
        }
        let mut intent = Intent::New;
        let mut attempts: Vec<PendingSpend> = Vec::new();
        for _ in 0..REFUSALS {
            let merge = alice
                .wallet
                .prepare_consolidation(&alice.spend, (1, 110), &with(&pool, intent))
                .expect("a refused merge never breaks the wallet")
                .expect("needs a merge");
            let (_, reserved) = reserve(&mut alice, merge);
            assert!(attempts.iter().all(|earlier| !is_retried || earlier.id == reserved.id));
            attempts.push(reserved);
            if is_retried {
                intent = Intent::Retry { id: reserved.id };
            } else {
                pool.ledger += EXPIRY + 1;
                alice.sync(&pool);
            }
        }
        pool.ledger += EXPIRY + 1;
        alice.sync(&pool);
        let mut merges = 0;
        while let Some(merge) = alice
            .wallet
            .prepare_consolidation(&alice.spend, (1, 110), &terms(&pool, 0))
            .expect("funded")
        {
            spend(&mut pool, merge);
            alice.sync(&pool);
            merges += 1;
            assert!(merges <= 3);
        }
        let withdraw = alice
            .wallet
            .prepare_withdraw(&alice.spend, (1, 110), &recipient(), &terms(&pool, 1));
        spend(&mut pool, withdraw.expect("funded after merging"));
        alice.sync(&pool);
        assert_eq!(alice.balance(1), 10);
        assert_recovers(&alice, &pool);
    }
}

fn devices_choose_different_deposits() {
    let mut pool = SimulatedPool::new();
    let mut inners = BTreeSet::new();
    let mut total = 0;
    for amount in 1..=DEVICES as u64 {
        let device = Person::new(1);
        let prepared = device.wallet.prepare_deposit(1, amount).expect("deposit is valid");
        inners.insert(prepared.call.inner);
        pool.deposit(&prepared.call).expect("another amount is another note");
        total += u128::from(amount);
    }
    assert!(inners.len() > DISTINCT_DEVICES);
    let mut owner = Person::new(1);
    owner.sync(&pool);
    assert_eq!(owner.balance(1), total);
}

pub fn outcomes() -> String {
    only_one_attempt_lands();
    attempts_share_one_status();
    separate_payment_keeps_reserved_notes_apart();
    reservations_survive_restarts();
    restored_wallet_waits();
    overlapping_requests();
    refused_merges();
    devices_choose_different_deposits();
    "refused payments land at most once, across retries, restarts and restores".to_owned()
}

fn falsify(batch: &Batch, edit: impl Fn(&mut EventBody)) -> Batch {
    let mut changed = batch.clone();
    let last = changed.events.len() - 1;
    edit(body(&mut changed, last));
    changed
}

fn hidden_landing() {
    let (mut pool, mut alice, mut bob, first, kept) = refused();
    pool.spend(&first).expect("the withheld payment lands");
    pool.ledger += 1;
    let honest = pool.batch(0);
    let lies = falsify(&honest, |body| {
        if let EventBody::Transfer {
            nullifiers, envelopes, ..
        } = body
        {
            *nullifiers = [Hex32([1; 32]), Hex32([2; 32])];
            *envelopes = [HexBytes(vec![0; 1217]), HexBytes(vec![0; 1217])];
        }
    });
    let mut later = lies.clone();
    later
        .events
        .retain(|event| event.first_leaf >= alice.wallet.next_index());
    alice.wallet.apply(&later).expect("the root still matches");
    let status = alice.wallet.status(&kept);
    assert!(matches!(status, SpendStatus::Contradicted(_)));
    assert_eq!(status.next_intent(kept.id, Intent::New), None);
    assert_eq!(alice.balance(1), 70);
    let mut reopened = Person::new(1);
    reopened.wallet.restore_pending(alice.wallet.pending().clone());
    reopened.wallet.apply(&lies).expect("cached events");
    assert_eq!(reopened.balance(1), 70);
    bob.wallet.apply(&lies).expect("the root still matches");
    assert_eq!(bob.balance(1), 0);
    for person in [&mut alice, &mut bob] {
        let mut rescanned = person.wallet.restarted();
        rescanned.apply(&honest).expect("honest events");
        person.wallet = rescanned;
    }
    assert!(matches!(alice.wallet.status(&kept), SpendStatus::Confirmed(_)));
    assert!(alice.wallet.pending().spends.is_empty());
    assert_eq!((alice.balance(1), bob.balance(1)), (110, u128::from(PAID)));
}

fn false_spend() {
    let (mut pool, mut alice, mut bob, _, kept) = refused();
    deposit(&bob, &mut pool, 1, 50);
    bob.sync(&pool);
    let own = bob.wallet.address().clone();
    let unrelated = pay(&bob, &own, 50, &terms(&pool, 0)).expect("funded");
    spend(&mut pool, unrelated);
    let start = alice.wallet.next_index();
    let lies = falsify(&pool.batch(start), |body| {
        if let EventBody::Transfer { nullifiers, .. } = body {
            *nullifiers = kept.nullifiers;
        }
    });
    alice.wallet.apply(&lies).expect("the root still matches");
    assert!(matches!(alice.wallet.status(&kept), SpendStatus::Unresolved { .. }));
    let again = pay(&alice, &own, 5, &terms(&pool, 0));
    assert!(matches!(again.err(), Some(RequestError::Unresolved { .. })));
    let mut rescanned = alice.wallet.restarted();
    rescanned.apply(&pool.batch(0)).expect("honest events");
    alice.wallet = rescanned;
    assert_eq!(alice.balance(1), 170);
    assert!(matches!(alice.wallet.status(&kept), SpendStatus::Unresolved { .. }));
}

fn recipients() {
    let mut pool = SimulatedPool::new();
    let mut alice = Person::new(1);
    deposit(&alice, &mut pool, 1, 100);
    alice.sync(&pool);
    let withdraw = alice
        .wallet
        .prepare_withdraw(&alice.spend, (1, 40), &recipient(), &terms(&pool, 1));
    spend(&mut pool, withdraw.expect("funded"));
    let honest = pool.batch(1);
    for text in ["\u{1b}[2Jsomebody else", "", "GAAA"] {
        let lies = falsify(&honest, |body| {
            if let EventBody::Withdraw { recipient, .. } = body {
                *recipient = text.to_owned();
            }
        });
        assert_eq!(alice.wallet.apply(&lies), Err(SyncError::Recipient { leaf: 1 }));
    }
    alice.wallet.apply(&honest).expect("honest events");
    assert!(StellarAddress::parse(RECIPIENT).is_ok());
}

fn foreign_addresses() {
    let bob = Person::new(2);
    let (here, elsewhere) = (context(1), context(2));
    let foreign = Address::derive(&Keys::derive(&bob.seed, &elsewhere).viewing, &elsewhere);
    assert_eq!(
        Address::from_text(&foreign.to_text(), &elsewhere).as_ref(),
        Ok(&foreign)
    );
    assert_eq!(
        Address::from_text(&foreign.to_text(), &here),
        Err(AddressError::WrongPool)
    );
    let mut network = here;
    network.network[0] ^= 1;
    assert_eq!(
        Address::from_text(&bob.wallet.address().to_text(), &network),
        Err(AddressError::WrongPool)
    );
    let first_version = "A".repeat(FIRST_ADDRESS_CHARACTERS);
    assert_eq!(Address::from_text(&first_version, &here), Err(AddressError::Version));
    let mut pool = SimulatedPool::new();
    let mut alice = Person::new(1);
    deposit(&alice, &mut pool, 1, 100);
    alice.sync(&pool);
    let refused = pay(&alice, &foreign, PAID, &terms(&pool, 0));
    assert_eq!(refused.err(), Some(RequestError::AnotherPool));
    let same_keys = Wallet::new(here, Keys::derive(&bob.seed, &here).viewing);
    assert_eq!(same_keys.address(), bob.wallet.address());
}

pub fn sources() -> String {
    hidden_landing();
    false_spend();
    recipients();
    foreign_addresses();
    "hidden and invented spends never free a reservation, a rescan repairs both".to_owned()
}
