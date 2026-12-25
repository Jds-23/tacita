use std::path::Path;
use std::time::{Duration, Instant};

use api::ErrorCode;
use api::encoding::Hex32;
use api::indexer::{EVENTS_PATH, EventsResponse, LEAVES_PATH, LeavesResponse, STATUS_PATH, StatusResponse};
use api::pool::{EventBody, PoolEvent, SpendCall};
use client::tree::Tree;
use reqwest::Method;
use services::xdr::ScVal;
use spec::note::{decode_digest, encode_digest};

use crate::http::get;
use crate::ledger::StoredEvent;
use crate::process::Service;
use crate::relayer::check_transport;
use crate::world::{SWAP_RATE, Site, TOKEN, Terms, XLM};

pub const AMOUNT: u64 = 10_000_000;
const LIMIT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(20);
const EVENTS_PER_RPC_PAGE: usize = 1000;
const CHUNK_LEAVES: u32 = 64;

pub async fn status(service: &Service) -> Result<StatusResponse, ErrorCode> {
    get(&service.url, STATUS_PATH).await
}

pub async fn wait_synced(site: &Site, service: &Service) -> StatusResponse {
    let next_index = site.next_index().await;
    let started = Instant::now();
    loop {
        match status(service).await {
            Ok(status) if status.next_index == next_index => return status,
            Ok(_) | Err(ErrorCode::Unavailable) => {}
            Err(code) => panic!("status answered {code:?}"),
        }
        assert!(started.elapsed() < LIMIT, "indexer did not sync: {}", service.log());
        tokio::time::sleep(POLL).await;
    }
}

pub async fn wait_log(service: &Service, expected: &str) {
    let started = Instant::now();
    while !service.log().contains(expected) {
        assert!(started.elapsed() < LIMIT, "{expected:?} is not in {}", service.log());
        tokio::time::sleep(POLL).await;
    }
}

async fn all_leaves(service: &Service, limit: u32) -> Vec<Hex32> {
    let mut leaves = Vec::new();
    loop {
        let path = format!("{LEAVES_PATH}?from={}&limit={limit}", leaves.len());
        let page: LeavesResponse = get(&service.url, &path).await.expect("leaves are served");
        assert_eq!(page.from as usize, leaves.len());
        assert!(page.leaves.len() <= limit as usize);
        if page.leaves.is_empty() {
            return leaves;
        }
        leaves.extend(page.leaves);
    }
}

async fn all_events(service: &Service, limit: u32) -> Vec<PoolEvent> {
    let mut events: Vec<PoolEvent> = Vec::new();
    loop {
        let from = events.last().map_or(0, |event| event.first_leaf + 1);
        let path = format!("{EVENTS_PATH}?from={from}&limit={limit}");
        let page: EventsResponse = get(&service.url, &path).await.expect("events are served");
        assert!(page.events.len() <= limit as usize);
        assert!(page.events.iter().all(|event| event.first_leaf >= from));
        if page.events.is_empty() {
            return events;
        }
        events.extend(page.events);
    }
}

fn root_of(leaves: &[Hex32]) -> Hex32 {
    let mut tree = Tree::new();
    let decoded: Vec<_> = leaves
        .iter()
        .map(|leaf| decode_digest(&leaf.0).expect("leaf is canonical"))
        .collect();
    tree.append(&decoded).expect("tree has room");
    Hex32(encode_digest(&tree.root()))
}

pub async fn check_served(site: &Site, service: &Service, first_event: u32) -> Vec<PoolEvent> {
    let status = wait_synced(site, service).await;
    assert_eq!(status.network.0, site.context.network);
    assert_eq!(status.pool, site.pool);
    assert_eq!(status.root, site.root().await);
    assert!(status.ledger <= site.sequence().await);
    let leaves = all_leaves(service, 4096).await;
    assert_eq!(leaves.len() as u32, status.next_index);
    assert_eq!(root_of(&leaves), status.root);
    let events = all_events(service, 256).await;
    let mut position = first_event;
    for event in &events {
        assert_eq!(event.first_leaf, position);
        for commitment in event.body.commitments() {
            assert_eq!(*commitment, leaves[position as usize]);
            position += 1;
        }
    }
    assert_eq!(position, status.next_index);
    events
}

fn check_event(event: &PoolEvent, call: &SpendCall) {
    let spend = call.spend();
    match (&event.body, call) {
        (
            EventBody::Transfer {
                nullifiers,
                commitments,
                envelopes,
            },
            SpendCall::Transfer { envelopes: sent, .. },
        ) => {
            assert_eq!((nullifiers, commitments), (&spend.nullifiers, &spend.commitments));
            assert_eq!(envelopes, sent);
        }
        (
            EventBody::Withdraw {
                nullifiers,
                commitments,
                asset,
                withdrawal,
                fee,
                recipient,
            },
            SpendCall::Withdraw { recipient: sent, .. },
        ) => {
            assert_eq!((nullifiers, commitments), (&spend.nullifiers, &spend.commitments));
            assert_eq!((asset, withdrawal, fee), (&spend.asset, &spend.withdrawal, &spend.fee));
            assert_eq!(recipient, sent);
        }
        (
            EventBody::Swap {
                nullifiers,
                commitments,
                asset_in,
                asset_out,
                withdrawal,
                fee,
                got,
                inner_out,
            },
            SpendCall::Swap { order, .. },
        ) => {
            assert_eq!(nullifiers, &spend.nullifiers);
            assert_eq!(commitments[..2], spend.commitments);
            assert_eq!(
                (asset_in, withdrawal, fee),
                (&spend.asset, &spend.withdrawal, &spend.fee)
            );
            assert_eq!((asset_out, inner_out), (&order.asset_out, &order.inner_out));
            assert_eq!(got.0, (spend.withdrawal.0 - spend.fee.0) * SWAP_RATE);
        }
        (body, _) => panic!("wrong event {body:?}"),
    }
}

async fn check_ranges(site: &Site, service: &Service) {
    let next = site.next_index().await;
    for path in [LEAVES_PATH, EVENTS_PATH] {
        for query in [
            "",
            "?from=0",
            "?limit=1",
            "?from=-1&limit=1",
            "?from=a&limit=1",
            "?from=0&limit=1&extra=1",
            "?from=4294967296&limit=1",
        ] {
            let answer = get::<serde_json::Value>(&service.url, &format!("{path}{query}")).await;
            assert_eq!(answer, Err(ErrorCode::MalformedRequest), "{path}{query}");
        }
        for (from, limit) in [(0, 0), (0, 4097), (next + 1, 1), (u32::MAX, 1)] {
            let query = format!("{path}?from={from}&limit={limit}");
            let answer = get::<serde_json::Value>(&service.url, &query).await;
            assert_eq!(answer, Err(ErrorCode::OutOfRange), "{query}");
        }
        check_transport(&service.url, path, Method::POST, "GET").await;
    }
    let query = format!("{EVENTS_PATH}?from=0&limit=257");
    let answer = get::<serde_json::Value>(&service.url, &query).await;
    assert_eq!(answer, Err(ErrorCode::OutOfRange));
    check_transport(&service.url, STATUS_PATH, Method::POST, "GET").await;
    let last: LeavesResponse = get(&service.url, &format!("{LEAVES_PATH}?from={next}&limit=1"))
        .await
        .expect("the end is in range");
    assert!(last.leaves.is_empty() && last.from == next);
    let middle: EventsResponse = get(&service.url, &format!("{EVENTS_PATH}?from={}&limit=2", next - 1))
        .await
        .expect("events are served");
    assert_eq!(middle.next_index, next);
    assert_eq!(all_leaves(service, 3).await, all_leaves(service, 4096).await);
    assert_eq!(all_events(service, 1).await, all_events(service, 256).await);
}

pub async fn add_noise(site: &Site) {
    let pool = site.pool.clone();
    site.mock
        .run(move |ledger| {
            for index in 0..=EVENTS_PER_RPC_PAGE {
                let event = StoredEvent {
                    ledger: ledger.sequence,
                    contract: pool.clone(),
                    transaction: format!("{index:064x}"),
                    topics: vec![ScVal::Symbol("noise".try_into().expect("symbol"))],
                    value: ScVal::Void,
                };
                ledger.events.push(event);
            }
        })
        .await;
}

fn corrupt_leaf(database: &Path, position: u32) {
    let connection = rusqlite::Connection::open(database).expect("database opens");
    let leaf: Vec<u8> = connection
        .query_row("SELECT digest FROM leaves WHERE position = ?1", [position + 1], |row| {
            row.get(0)
        })
        .expect("leaf exists");
    connection
        .execute(
            "UPDATE leaves SET digest = ?1 WHERE position = ?2",
            rusqlite::params![leaf, position],
        )
        .expect("leaf is replaced");
}

pub async fn check(site: &Site) {
    let database = site.directory.join("data/indexer.sqlite");
    let terms = Terms {
        relayer: site.user.address(),
        fee: 1000,
        expiry_ledger: site.sequence().await + 100_000,
    };
    for asset in [XLM, TOKEN] {
        site.deposit(asset, AMOUNT * 10).await;
    }
    let calls = [
        site.transfer(&terms).await,
        site.withdraw(&terms, TOKEN, AMOUNT, &site.pair).await,
        site.swap(&terms, AMOUNT).await,
    ];
    add_noise(site).await;
    for call in &calls {
        site.mock.run(|ledger| ledger.close()).await;
        site.apply(call).await.expect("the pool accepts the call");
    }
    let service = site.start_indexer(&database).await.expect("indexer starts");
    let events = check_served(site, &service, 0).await;
    assert_eq!(events.len(), 5);
    assert!(matches!(&events[1].body, EventBody::Deposit { asset: TOKEN, amount, .. } if amount.0 == AMOUNT * 10));
    for (event, call) in events[2..].iter().zip(&calls) {
        check_event(event, call);
    }
    check_ranges(site, &service).await;

    site.deposit(XLM, AMOUNT).await;
    check_served(site, &service, 0).await;

    site.mock.run(|ledger| ledger.is_down = true).await;
    wait_log(&service, "RPC error").await;
    assert!(status(&service).await.is_ok(), "an RPC outage hides verified data");
    site.mock.run(|ledger| ledger.is_down = false).await;

    site.mock.run(|ledger| ledger.other_root = Some([1; 32])).await;
    wait_log(&service, "root differs from the chain").await;
    assert_eq!(status(&service).await, Err(ErrorCode::Unavailable));
    site.mock.run(|ledger| ledger.other_root = None).await;
    check_served(site, &service, 0).await;

    let served = status(&service).await.expect("status").next_index;
    let next_event = site.mock.run(|ledger| ledger.events.len()).await;
    site.mock
        .run(move |ledger| {
            ledger.altered_event = (next_event..next_event + 8).find(|index| *index >= next_event);
        })
        .await;
    site.deposit(XLM, AMOUNT).await;
    let position = site
        .mock
        .run(move |ledger| {
            (next_event..ledger.events.len()).find(|index| {
                matches!(ledger.events[*index].topics.first(), Some(ScVal::Symbol(name)) if name.as_slice() == b"deposit")
            })
        })
        .await;
    site.mock.run(move |ledger| ledger.altered_event = position).await;
    wait_log(&service, "pool event does not match its commitment").await;
    assert_eq!(status(&service).await.expect("status").next_index, served);
    site.mock.run(|ledger| ledger.altered_event = None).await;
    let before = check_served(site, &service, 0).await;
    service.kill().await;

    let service = site.start_indexer(&database).await.expect("indexer restarts");
    assert_eq!(check_served(site, &service, 0).await, before);
    assert!(
        !service.log().contains("events 1 "),
        "a restart downloaded events again"
    );
    service.kill().await;

    check_retention(site, &database, &before).await;
    check_databases(site, &database).await;
}

async fn check_retention(site: &Site, database: &Path, before: &[PoolEvent]) {
    let start = site.next_index().await;
    for _ in 0..CHUNK_LEAVES + 3 {
        site.deposit(XLM, AMOUNT).await;
    }
    site.mock
        .run(|ledger| {
            ledger.close();
            ledger.close();
            ledger.oldest = ledger.sequence;
        })
        .await;
    let kept = site.next_index().await;
    site.deposit(XLM, AMOUNT).await;
    let service = site.start_indexer(database).await.expect("indexer restarts");
    let status = wait_synced(site, &service).await;
    assert_eq!(status.root, site.root().await);
    let leaves = all_leaves(&service, 4096).await;
    assert_eq!(root_of(&leaves), status.root);
    let events = all_events(&service, 256).await;
    assert_eq!(events[..before.len()], *before);
    let positions: Vec<_> = events[before.len()..].iter().map(|event| event.first_leaf).collect();
    assert_eq!(positions, [kept], "only the retained event is known");
    wait_log(&service, &format!("without_events {}", kept - start)).await;
    site.deposit(XLM, AMOUNT).await;
    wait_synced(site, &service).await;
    assert_eq!(all_events(&service, 256).await.len(), before.len() + 2);
    assert!(service.terminate().await.success());
}

async fn check_databases(site: &Site, database: &Path) {
    corrupt_leaf(database, 3);
    let service = site.start_indexer(database).await.expect("indexer restarts");
    wait_log(&service, "root differs from the chain, first at leaf 3").await;
    assert_eq!(status(&service).await, Err(ErrorCode::Unavailable));
    for path in [LEAVES_PATH, EVENTS_PATH] {
        let answer = get::<serde_json::Value>(&service.url, &format!("{path}?from=0&limit=1")).await;
        assert_eq!(answer, Err(ErrorCode::Unavailable));
    }
    service.kill().await;
    std::fs::remove_dir_all(database.parent().expect("data directory")).expect("database is deleted");
    site.mock
        .run(|ledger| ledger.oldest = crate::ledger::FIRST_LEDGER - 1000)
        .await;
    let service = site.start_indexer(database).await.expect("indexer starts again");
    check_served(site, &service, 0).await;
    service.kill().await;

    let connection = rusqlite::Connection::open(database).expect("database opens");
    connection
        .execute("UPDATE origin SET pool = ?1", [&site.pair])
        .expect("origin is replaced");
    drop(connection);
    match site.start_indexer(database).await {
        Ok(_) => panic!("the database of another pool was used"),
        Err(error) => assert!(error.contains("another pool"), "{error}"),
    }
}
