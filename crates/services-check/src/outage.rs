use std::time::{Duration, Instant};

use api::ErrorCode;
use api::encoding::encode_hex;
use services::deployment::TESTNET_PASSPHRASE;
use services::rpc::Rpc;

use crate::faucet::{self, ask, deposits_of, paid};
use crate::front::{Fault, Front};
use crate::http::submit;
use crate::indexer::{AMOUNT, add_noise, check_served, status, wait_log, wait_synced};
use crate::process::Service;
use crate::relayer::{
    NOTE, SPEND, Setup, closed_count, land, sent, wait_closed, wait_idle, wait_landed, wait_sent, withdraw_terms,
};
use crate::world::{RPC_KEY, Site, XLM, random_digest};

const SERVERS: usize = 3;
const FAR_BEHIND: u32 = 50;
const SLIGHTLY_BEHIND: u32 = 4;
const RETURN_LIMIT: Duration = Duration::from_secs(45);
const QUIET_PERIOD: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(20);
const CONCURRENT_CALLS: usize = 200;
const CHECKS_PER_BURST: usize = 4;
const FIRST: &str = "using RPC server 1 of 3";
const SECOND: &str = "using RPC server 2 of 3";

async fn add_servers(site: &mut Site) -> Vec<Front> {
    site.mock
        .run(|ledger| {
            ledger.is_recording = true;
            (0..=FAR_BEHIND).for_each(|_| ledger.close());
        })
        .await;
    let mut fronts = Vec::new();
    for _ in 0..SERVERS {
        fronts.push(Front::start(&site.mock, Fault::None).await);
    }
    site.servers = fronts
        .iter()
        .map(|front| format!("{}/?key={RPC_KEY}", front.url))
        .collect();
    fronts
}

fn set_all(fronts: &[Front], fault: Fault) {
    fronts.iter().for_each(|front| front.set(fault));
}

async fn wait_logs(service: &Service, text: &str, count: usize, limit: Duration) {
    let started = Instant::now();
    while service.log().matches(text).count() < count {
        assert!(started.elapsed() < limit, "{text:?} is missing in {}", service.log());
        tokio::time::sleep(POLL).await;
    }
}

async fn withdraw_once(site: &Site, service: &Service, setup: &Setup) {
    let terms = withdraw_terms(service).await;
    let call = site.withdraw(&terms, XLM, SPEND, &site.user.address()).await;
    let (before, start) = (sent(site).await, closed_count(site).await);
    land(site, service, &call).await;
    wait_idle(setup).await;
    assert_eq!(sent(site).await, before + 1, "another transaction was sent");
    assert_eq!(closed_count(site).await, start + 1);
    let landed = wait_landed(site, &call).await;
    let repeated = submit(&service.url, &call).await.expect("the call is known");
    assert_eq!(encode_hex(&repeated.0), landed);
}

pub async fn check_first_server(site: &mut Site) {
    let fronts = add_servers(site).await;
    site.deposit(XLM, NOTE * 2).await;
    let setup = Setup::new(site, "start", |_| {}).await;
    let database = site.directory.join("data/indexer.sqlite");
    for fault in [
        Fault::Unreachable,
        Fault::Silent,
        Fault::Status,
        Fault::Error,
        Fault::Page,
        Fault::EmptyResult,
        Fault::OtherNetwork,
        Fault::Behind(FAR_BEHIND),
    ] {
        fronts[0].set(fault);
        fronts[0].asked().clear();
        let (indexer, relayer) = tokio::join!(site.start_indexer(&database), setup.start(site));
        let indexer = indexer.unwrap_or_else(|error| panic!("{fault:?}: {error}"));
        withdraw_once(site, &relayer, &setup).await;
        check_served(site, &indexer, 0).await;
        assert_eq!(fronts[0].work(), 0, "a server with {fault:?} was used");
        for service in [indexer, relayer] {
            assert!(service.log().contains(SECOND) && !service.log().contains(FIRST));
            service.kill().await;
        }
    }
    set_all(&fronts, Fault::OtherNetwork);
    for error in [
        setup.try_start(site).await.err(),
        site.start_indexer(&database).await.err(),
    ] {
        assert!(error.is_some_and(|text| text.contains("another network")));
    }
    check_bursts(site, &fronts).await;
}

async fn check_bursts(site: &Site, fronts: &[Front]) {
    for (fault, is_answered) in [(Fault::Status, false), (Fault::None, true)] {
        set_all(fronts, fault);
        let rpc = Rpc::new("check", &site.servers, TESTNET_PASSPHRASE).expect("servers");
        fronts.iter().for_each(|front| front.asked().clear());
        let calls: Vec<_> = (0..CONCURRENT_CALLS)
            .map(|_| {
                let rpc = rpc.clone();
                tokio::spawn(async move { rpc.pin().await.is_ok() })
            })
            .collect();
        for call in calls {
            assert_eq!(call.await.expect("call ends"), is_answered);
        }
        for front in fronts {
            let checks = front.count("getNetwork");
            assert!(checks <= CHECKS_PER_BURST, "{checks} checks for one burst of calls");
        }
    }
}

pub async fn check_relayer(site: &mut Site) {
    let fronts = add_servers(site).await;
    site.deposit(XLM, NOTE * 2).await;
    let setup = Setup::new(site, "relayer", |_| {}).await;
    let mut service = setup.start(site).await;
    withdraw_once(site, &service, &setup).await;
    assert_eq!(fronts[1].work() + fronts[2].work(), 0, "a backup server was used");

    fronts[1].set(Fault::Behind(SLIGHTLY_BEHIND));
    fronts[0].set(Fault::Unreachable);
    withdraw_once(site, &service, &setup).await;
    withdraw_once(site, &service, &setup).await;
    assert!(fronts[1].work() > 0 && fronts[2].work() == 0);
    fronts[1].set(Fault::None);
    fronts[0].set(Fault::None);
    wait_logs(&service, FIRST, 2, RETURN_LIMIT).await;
    withdraw_once(site, &service, &setup).await;

    for fault in [
        Fault::BrokenXdr,
        Fault::LosesSends,
        Fault::ForgetsTransactions { claims_history: false },
        Fault::ForgetsTransactions { claims_history: true },
    ] {
        service = restart(site, &fronts, service, &setup).await;
        fronts[0].set(fault);
        withdraw_once(site, &service, &setup).await;
    }
    for fault in [Fault::LosesSends, Fault::DiesAfterSend] {
        service = restart(site, &fronts, service, &setup).await;
        check_unclosed_send(site, &fronts[0], fault, &service, &setup).await;
    }
    service = restart(site, &fronts, service, &setup).await;
    check_blackout(site, &fronts, &service, &setup).await;
    assert!(service.terminate().await.success());
}

async fn restart(site: &Site, fronts: &[Front], service: Service, setup: &Setup) -> Service {
    service.kill().await;
    set_all(fronts, Fault::None);
    setup.start(site).await
}

async fn check_unclosed_send(site: &Site, first: &Front, fault: Fault, service: &Service, setup: &Setup) {
    let terms = withdraw_terms(service).await;
    let call = site.withdraw(&terms, XLM, SPEND, &site.user.address()).await;
    let (before, start) = (sent(site).await, closed_count(site).await);
    site.pause().await;
    first.set(fault);
    let hash = submit(&service.url, &call).await.expect("the call is submitted");
    tokio::time::sleep(QUIET_PERIOD).await;
    assert_eq!(submit(&service.url, &call).await, Ok(hash));
    assert_eq!(closed_count(site).await, start);
    site.resume().await;
    assert_eq!(wait_landed(site, &call).await, encode_hex(&hash.0));
    wait_idle(setup).await;
    assert_eq!(sent(site).await, before + 1, "{fault:?}");
    assert_eq!(closed_count(site).await, start + 1, "{fault:?}");
}

async fn check_blackout(site: &Site, fronts: &[Front], service: &Service, setup: &Setup) {
    let terms = withdraw_terms(service).await;
    let recipient = site.user.address();
    let pending = site.withdraw(&terms, XLM, SPEND, &recipient).await;
    let refused = site.withdraw(&terms, XLM, SPEND, &recipient).await;
    let (before, start) = (sent(site).await, closed_count(site).await);
    site.pause().await;
    let hash = submit(&service.url, &pending).await.expect("the call is submitted");
    set_all(fronts, Fault::Unreachable);
    assert_eq!(submit(&service.url, &refused).await, Err(ErrorCode::Unavailable));
    assert_eq!(submit(&service.url, &pending).await, Ok(hash), "the outage lost a call");
    site.resume().await;
    wait_landed(site, &pending).await;
    tokio::time::sleep(QUIET_PERIOD).await;
    set_all(fronts, Fault::None);
    wait_idle(setup).await;
    assert_eq!(submit(&service.url, &pending).await, Ok(hash));
    assert_eq!(sent(site).await, before + 1);
    assert_eq!(closed_count(site).await, start + 1);
    land(site, service, &refused).await;
    wait_idle(setup).await;
}

async fn watch_status(service: &Service, period: Duration) {
    let started = Instant::now();
    let mut last = (0, 0);
    while started.elapsed() < period {
        let status = status(service).await.expect("verified data stays available");
        let current = (status.ledger, status.next_index);
        assert!(current >= last, "the indexer moved from {last:?} to {current:?}");
        last = current;
        tokio::time::sleep(POLL).await;
    }
}

pub async fn check_indexer(site: &mut Site) {
    let fronts = add_servers(site).await;
    let database = site.directory.join("data/indexer.sqlite");
    site.deposit(XLM, AMOUNT).await;
    add_noise(site).await;
    site.deposit(XLM, AMOUNT).await;
    site.mock.run(|ledger| ledger.close()).await;
    fronts[0].set(Fault::DiesAfterFirstPage);
    let service = site.start_indexer(&database).await.expect("indexer starts");
    check_served(site, &service, 0).await;
    let pages = |front: &Front| -> Vec<bool> {
        let asked = front.asked();
        let events = asked.iter().filter(|asked| asked.method == "getEvents");
        events
            .map(|asked| asked.params["pagination"]["cursor"].is_string())
            .collect()
    };
    assert_eq!(pages(&fronts[0]), [false, true]);
    assert_eq!(
        pages(&fronts[1])[..2],
        [false, true],
        "the read did not restart on the second server"
    );

    fronts[1].set(Fault::Behind(SLIGHTLY_BEHIND));
    watch_status(&service, QUIET_PERIOD).await;
    site.deposit(XLM, AMOUNT).await;
    check_served(site, &service, 0).await;

    fronts[0].set(Fault::OtherRoot);
    let switched = async {
        wait_logs(&service, FIRST, 2, RETURN_LIMIT).await;
        wait_logs(&service, SECOND, 2, RETURN_LIMIT).await;
        site.deposit(XLM, AMOUNT).await;
        wait_synced(site, &service).await;
    };
    let watched = watch_status(&service, RETURN_LIMIT / 2);
    tokio::join!(switched, watched);
    assert!(!service.log().contains("indexer root differs"));

    set_all(&fronts, Fault::Unreachable);
    wait_log(&service, "RPC is unreachable").await;
    watch_status(&service, QUIET_PERIOD).await;
    site.deposit(XLM, AMOUNT).await;
    fronts[2].set(Fault::None);
    let events = check_served(site, &service, 0).await;
    assert_eq!(events.len(), 5);
    service.kill().await;

    site.deposit(XLM, AMOUNT).await;
    let oldest = site
        .mock
        .run(|ledger| {
            (0..FAR_BEHIND).for_each(|_| ledger.close());
            ledger.sequence - 1
        })
        .await;
    site.deposit(XLM, AMOUNT).await;
    fronts[1].set(Fault::ShortHistory(oldest));
    fronts[2].set(Fault::ShortHistory(oldest));
    let service = site.start_indexer(&database).await.expect("indexer restarts");
    wait_log(&service, "waiting for the RPC servers that do not answer").await;
    assert_eq!(status(&service).await, Err(ErrorCode::Unavailable));
    fronts[0].set(Fault::None);
    let events = check_served(site, &service, 0).await;
    assert_eq!(events.len(), 7, "events were lost");
    assert!(!service.log().contains("without_events 1"));
    service.kill().await;
}

async fn pay_once(site: &Site, service: &Service, fronts: &[Front], fault: Fault, is_first_only: bool) {
    let inner = random_digest();
    let (before, start) = (sent(site).await, closed_count(site).await);
    if is_first_only {
        fronts[0].set(fault);
    } else {
        set_all(fronts, fault);
    }
    let url = service.url.clone();
    let asked = tokio::spawn(async move { ask(&url, &inner).await });
    wait_sent(site, before + 1).await;
    tokio::time::sleep(QUIET_PERIOD).await;
    if !is_first_only {
        set_all(fronts, Fault::None);
    }
    let transaction = asked.await.expect("request ends").expect("the deposit is submitted");
    wait_closed(site, start + 1).await;
    tokio::time::sleep(QUIET_PERIOD).await;
    assert_eq!(ask(&service.url, &inner).await, Ok(transaction), "{fault:?}");
    assert_eq!(sent(site).await, before + 1, "{fault:?}: another deposit was sent");
    assert_eq!(closed_count(site).await, start + 1, "{fault:?}");
    assert_eq!(deposits_of(site, &inner).await, 1, "{fault:?}");
}

async fn restart_faucet(site: &Site, fronts: &[Front], service: Service, setup: &faucet::Setup) -> Service {
    service.kill().await;
    set_all(fronts, Fault::None);
    setup.start(site).await
}

pub async fn check_faucet(site: &mut Site) {
    let fronts = add_servers(site).await;
    fronts[0].set(Fault::Unreachable);
    fronts[1].set(Fault::Behind(SLIGHTLY_BEHIND));
    let setup = faucet::Setup::new(site, "outage", |_| {});
    let mut service = setup.start(site).await;
    assert!(fronts[1].work() > 0 && fronts[2].work() == 0);
    service = restart_faucet(site, &fronts, service, &setup).await;
    let (before, start) = (sent(site).await, closed_count(site).await);
    let inners = [random_digest(), random_digest()];
    paid(site, &service, &inners[0]).await;
    wait_log(&service, "deposit Succeeded").await;
    fronts[1].set(Fault::Behind(SLIGHTLY_BEHIND));
    fronts[0].set(Fault::Unreachable);
    paid(site, &service, &inners[1]).await;
    assert_eq!(
        sent(site).await,
        before + inners.len(),
        "a deposit used an old sequence number"
    );
    assert_eq!(closed_count(site).await, start + inners.len());
    for inner in &inners {
        assert_eq!(deposits_of(site, inner).await, 1);
    }
    assert_eq!(site.mock.run(|ledger| ledger.fundings).await, 1);

    for (fault, is_first_only) in [
        (Fault::LosesSends, true),
        (Fault::LosesSends, false),
        (Fault::DiesAfterSend, true),
        (Fault::ForgetsTransactions { claims_history: true }, true),
    ] {
        service = restart_faucet(site, &fronts, service, &setup).await;
        pay_once(site, &service, &fronts, fault, is_first_only).await;
    }

    for fault in [Fault::LosesSends, Fault::DiesAfterSend] {
        service = restart_faucet(site, &fronts, service, &setup).await;
        let inner = random_digest();
        let (before, start) = (sent(site).await, closed_count(site).await);
        site.pause().await;
        fronts[0].set(fault);
        let url = service.url.clone();
        let asked = tokio::spawn(async move { ask(&url, &inner).await });
        wait_sent(site, before + 1).await;
        asked.abort();
        service.kill().await;
        fronts[0].set(Fault::Unreachable);
        service = setup.start(site).await;
        assert!(service.log().contains("resumed 1 unfinished deposits"));
        site.resume().await;
        wait_closed(site, start + 1).await;
        ask(&service.url, &inner).await.expect("the deposit is known");
        assert_eq!(
            sent(site).await,
            before + 1,
            "{fault:?}: a restart sent another deposit"
        );
        assert_eq!(deposits_of(site, &inner).await, 1, "{fault:?}");
    }

    service = restart_faucet(site, &fronts, service, &setup).await;
    let (before, inner) = (sent(site).await, random_digest());
    set_all(&fronts, Fault::Unreachable);
    assert_eq!(ask(&service.url, &inner).await, Err(ErrorCode::Unavailable));
    fronts[2].set(Fault::None);
    paid(site, &service, &inner).await;
    assert_eq!(sent(site).await, before + 1);
    assert_eq!(deposits_of(site, &inner).await, 1);
    assert!(service.terminate().await.success());
}
