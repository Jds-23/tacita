use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use api::ErrorCode;
use api::encoding::{Hex32, encode_hex};
use api::faucet::{FAUCET_PATH, FaucetResponse, FaucetStatus};
use reqwest::Method;
use serde_json::{Value, json};
use services::xdr::{AccountId, ScAddress, ScVal};

use crate::http::{get, post, post_as};
use crate::process::Service;
use crate::relayer::{check_transport, closed_count, closed_since, sent, slow_request, wait_closed, wait_sent};
use crate::world::{Site, TOKEN, XLM, binary, random_digest, secret};

const AMOUNT: u64 = 1_000_000_000;
const SHIPPED_POLICY: &str = "scripts/faucet-policy.json";
const PRIVATE_MODE: u32 = 0o600;
const EXPOSED_MODE: u32 = 0o644;
const NEARLY_EMPTY_STROOPS: i64 = 20_000_000;
const LOW_STROOPS: i64 = 15_000_000_000;
const FRIENDBOT_STROOPS: i64 = 100_000_000_000;
const CHUNK_LEAVES: u32 = 64;
const EXPIRED_OFFSET: u64 = 1_000;
const WAIT_LIMIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);

pub struct Setup {
    secret_file: PathBuf,
    policy_file: PathBuf,
    journal_file: PathBuf,
    policy: Value,
    client_address: &'static str,
}

impl Setup {
    pub fn new(site: &Site, name: &str, change: impl FnOnce(&mut Value)) -> Self {
        let text = std::fs::read_to_string(SHIPPED_POLICY).expect("shipped faucet policy");
        let mut policy: Value = serde_json::from_str(&text).expect("shipped faucet policy is JSON");
        policy["requests_per_minute"] = json!({ "client": 1000, "total": 1000 });
        change(&mut policy);
        let file = |suffix: &str| site.directory.join(format!("{name}-{suffix}"));
        let setup = Self {
            secret_file: file("state/secret"),
            policy_file: file("policy.json"),
            journal_file: file("journal.sqlite"),
            policy,
            client_address: "peer",
        };
        setup.write_policy(&setup.policy);
        setup
    }

    fn write_policy(&self, policy: &Value) {
        std::fs::write(&self.policy_file, policy.to_string()).expect("policy file");
    }

    async fn try_start(&self, site: &Site) -> Result<Service, String> {
        let environment = [
            ("TACITA_DEPLOYMENT", site.deployment.display().to_string()),
            ("TACITA_RPC_URL", site.rpc_url()),
            ("TACITA_FRIENDBOT_URL", site.friendbot_url()),
            ("TACITA_CLIENT_ADDRESS", self.client_address.to_owned()),
            ("TACITA_FAUCET_LISTEN", "127.0.0.1:0".to_owned()),
            ("TACITA_FAUCET_POLICY", self.policy_file.display().to_string()),
            ("TACITA_FAUCET_SECRET_FILE", self.secret_file.display().to_string()),
            ("TACITA_FAUCET_JOURNAL", self.journal_file.display().to_string()),
        ];
        Service::try_start(&binary("faucet"), &site.log_path("faucet"), &environment).await
    }

    pub async fn start(&self, site: &Site) -> Service {
        let service = self
            .try_start(site)
            .await
            .unwrap_or_else(|error| panic!("faucet: {error}"));
        secret(
            "faucet key",
            std::fs::read_to_string(&self.secret_file).expect("faucet secret"),
        );
        service
    }
}

fn body(inner: &Hex32) -> String {
    json!({ "asset": XLM, "inner": inner }).to_string()
}

pub async fn ask(service: &str, inner: &Hex32) -> Result<Hex32, ErrorCode> {
    let answer: Result<FaucetResponse, _> = post(service, FAUCET_PATH, body(inner)).await.answer();
    answer.map(|answer| answer.transaction)
}

async fn status(service: &Service) -> Result<FaucetStatus, ErrorCode> {
    get(&service.url, FAUCET_PATH).await
}

async fn account(service: &Service) -> AccountId {
    let address = status(service).await.expect("status is served").account;
    match address.parse() {
        Ok(ScAddress::Account(account)) => account,
        other => panic!("faucet account is {other:?}"),
    }
}

pub async fn paid(site: &Site, service: &Service, inner: &Hex32) -> Hex32 {
    let count = closed_count(site).await;
    let transaction = ask(&service.url, inner)
        .await
        .unwrap_or_else(|code| panic!("the faucet refused: {code:?}, {}", service.log()));
    wait_closed(site, count + 1).await;
    transaction
}

pub async fn deposits_of(site: &Site, inner: &Hex32) -> usize {
    let (pool, inner) = (site.pool.clone(), inner.0);
    site.mock
        .run(move |ledger| {
            let holds = |value: &ScVal| match value {
                ScVal::Map(Some(map)) => matches!(
                    services::chain::field(map, "inner"),
                    Some(ScVal::Bytes(bytes)) if bytes.as_slice() == inner
                ),
                _ => false,
            };
            let mut events = ledger.events.iter();
            events
                .by_ref()
                .filter(|event| event.contract == pool && holds(&event.value))
                .count()
        })
        .await
}

async fn check_startup(site: &Site) {
    let setup = Setup::new(site, "startup", |_| {});
    let refused = async |expected: &str| match setup.try_start(site).await {
        Ok(_) => panic!("faucet started, expected: {expected}"),
        Err(error) => assert!(
            error.contains(expected) && !error.contains("panicked"),
            "{error:?} lacks {expected:?}"
        ),
    };
    let deployment = std::fs::read_to_string(&site.deployment).expect("deployment");
    let mainnet = deployment.replace("Test SDF Network ; September 2015", "Public Global Stellar Network");
    std::fs::write(&site.deployment, mainnet).expect("deployment");
    refused("only testnet").await;
    std::fs::write(&site.deployment, &deployment).expect("deployment");
    site.mock.run(|ledger| ledger.is_other_network = true).await;
    refused("another network").await;
    site.mock.run(|ledger| ledger.is_other_network = false).await;
    site.mock.run(|ledger| ledger.is_down = true).await;
    refused("RPC error").await;
    site.mock.run(|ledger| ledger.is_down = false).await;
    for (name, value) in [
        ("requests_per_minute", json!({ "client": 0, "total": 1 })),
        ("deposits_per_day", json!({ "client": 1, "total": 0 })),
        ("waiting", json!(0)),
        ("maximum_cost_stroops", json!(1)),
        ("low_balance_stroops", json!(AMOUNT)),
        ("amount", json!("1")),
    ] {
        let mut policy = setup.policy.clone();
        policy[name] = value;
        setup.write_policy(&policy);
        refused("policy").await;
    }
    setup.write_policy(&setup.policy);
    assert!(!setup.secret_file.exists(), "a refused start created a key");
    assert_eq!(site.mock.run(|ledger| ledger.fundings).await, 0);

    let service = setup.start(site).await;
    let mode = std::fs::metadata(&setup.secret_file)
        .expect("created secret")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, PRIVATE_MODE);
    let first = status(&service).await.expect("status is served");
    assert_eq!(site.mock.run(|ledger| ledger.fundings).await, 1);
    service.kill().await;
    let service = setup.start(site).await;
    assert_eq!(status(&service).await, Ok(first), "a restart changed the account");
    assert_eq!(site.mock.run(|ledger| ledger.fundings).await, 1);
    service.kill().await;

    let mode = |mode| {
        std::fs::set_permissions(&setup.secret_file, std::fs::Permissions::from_mode(mode)).expect("file mode");
    };
    mode(EXPOSED_MODE);
    refused("readable by other users").await;
    mode(PRIVATE_MODE);
    std::fs::write(&setup.secret_file, "S").expect("secret file");
    refused("not a Stellar secret key").await;
}

async fn check_hostile_requests(site: &Site, service: &Service) {
    let before = sent(site).await;
    let malformed = ErrorCode::MalformedRequest;
    let inner = random_digest().to_string();
    let request = |asset: Value, inner: &str| json!({ "asset": asset, "inner": inner }).to_string();
    for (body, code) in [
        (String::new(), malformed),
        ("{".to_owned(), malformed),
        ("null".to_owned(), malformed),
        ("[".repeat(1000), malformed),
        (json!({ "asset": XLM }).to_string(), malformed),
        (json!({ "inner": inner }).to_string(), malformed),
        (
            json!({ "asset": XLM, "inner": inner, "amount": "5" }).to_string(),
            malformed,
        ),
        (json!({ "asset": XLM, "inner": 1 }).to_string(), malformed),
        (request(json!("1"), &inner), malformed),
        (request(json!(-1), &inner), malformed),
        (request(json!(4_294_967_296_u64), &inner), malformed),
        (request(json!(XLM), ""), malformed),
        (request(json!(XLM), &inner[2..]), malformed),
        (request(json!(XLM), &format!("{inner}00")), malformed),
        (request(json!(XLM), &format!("0x{inner}")), malformed),
        (request(json!(XLM), &"g".repeat(64)), malformed),
        (request(json!(XLM), &"AB".repeat(32)), malformed),
        (request(json!(XLM), &"ff".repeat(32)), malformed),
        (
            format!("{}{}", request(json!(XLM), &inner), " ".repeat(4096)),
            malformed,
        ),
        (request(json!(0), &inner), ErrorCode::UnsupportedAsset),
        (request(json!(TOKEN), &inner), ErrorCode::UnsupportedAsset),
        (request(json!(u32::MAX), &inner), ErrorCode::UnsupportedAsset),
    ] {
        let label: String = body.chars().take(100).collect();
        let answer = post(&service.url, FAUCET_PATH, body).await.answer::<Value>();
        assert_eq!(answer, Err(code), "{label}");
    }
    check_transport(&service.url, FAUCET_PATH, Method::DELETE, "POST").await;
    slow_request(service.url.clone(), FAUCET_PATH).await;
    assert_eq!(sent(site).await, before, "a hostile request was paid");
}

async fn check_deposits(site: &Site, service: &Service) {
    let status = status(service).await.expect("status is served");
    assert_eq!((status.asset, status.amount.0), (XLM, AMOUNT));
    assert_eq!(status.pool, site.pool);
    assert_eq!(status.network.0, crate::ledger::network());
    let start = closed_count(site).await;
    let held = site.balance(XLM, &site.pool).await;
    let inner = random_digest();
    let transaction = paid(site, service, &inner).await;
    assert_eq!(site.balance(XLM, &site.pool).await, held + AMOUNT);
    assert_eq!(deposits_of(site, &inner).await, 1);
    let closed = closed_since(site, start).await;
    assert!(closed.len() == 1 && closed[0].is_success);
    assert_eq!(closed[0].hash, encode_hex(&transaction.0));
    assert_eq!(closed[0].transaction.source_account.to_string(), status.account);
    assert_eq!(ask(&service.url, &inner).await, Ok(transaction));

    let shared = random_digest();
    let inners = [shared, shared, shared, shared, random_digest(), random_digest()];
    site.pause().await;
    let copies = inners.map(|inner| {
        let url = service.url.clone();
        tokio::spawn(async move { ask(&url, &inner).await })
    });
    wait_sent(site, start + 2).await;
    site.resume().await;
    let mut answers = Vec::new();
    for copy in copies {
        answers.push(copy.await.expect("request ends").expect("the deposit is paid"));
    }
    wait_closed(site, start + 4).await;
    assert!(answers[..4].iter().all(|answer| *answer == answers[0]));
    assert_eq!(site.balance(XLM, &site.pool).await, held + 4 * AMOUNT);
    for inner in &inners {
        assert_eq!(deposits_of(site, inner).await, 1);
    }
    let sequences: Vec<_> = closed_since(site, start)
        .await
        .iter()
        .map(|entry| entry.transaction.seq_num.0)
        .collect();
    assert_eq!(sequences.len(), 4);
    assert!(sequences.windows(2).all(|pair| pair[1] == pair[0] + 1));
}

async fn check_boundary(site: &Site, service: &Service) {
    while site.next_index().await % CHUNK_LEAVES != CHUNK_LEAVES - 2 {
        site.deposit(XLM, 1).await;
    }
    let start = closed_count(site).await;
    site.pause().await;
    let inner = random_digest();
    ask(&service.url, &inner).await.expect("the deposit is submitted");
    for _ in 0..4 {
        site.deposit(XLM, 1).await;
    }
    site.resume().await;
    wait_closed(site, start + 1).await;
    assert!(closed_since(site, start).await[0].is_success);
    assert_eq!(deposits_of(site, &inner).await, 1);
}

async fn check_locked_journal(site: &Site, setup: &Setup, service: &Service) {
    let inner = random_digest();
    let (before, start) = (sent(site).await, closed_count(site).await);
    site.pause().await;
    site.mock.run(|ledger| ledger.lost_replies = 1).await;
    let url = service.url.clone();
    let asked = tokio::spawn(async move { ask(&url, &inner).await });
    wait_sent(site, before + 1).await;
    let journal = rusqlite::Connection::open(&setup.journal_file).expect("journal opens");
    journal.execute_batch("BEGIN IMMEDIATE").expect("journal is locked");
    let started = Instant::now();
    while !service.log().contains("deposit journal") {
        assert!(started.elapsed() < WAIT_LIMIT, "the journal was not used");
        tokio::time::sleep(POLL).await;
    }
    journal.execute_batch("ROLLBACK").expect("journal is unlocked");
    let transaction = asked.await.expect("request ends").expect("the deposit is submitted");
    assert_eq!(ask(&service.url, &inner).await, Ok(transaction));
    site.resume().await;
    wait_closed(site, start + 1).await;
    assert_eq!(ask(&service.url, &inner).await, Ok(transaction));
    assert_eq!(sent(site).await, before + 1, "a pending deposit was sent twice");
    assert_eq!(deposits_of(site, &inner).await, 1);
}

async fn check_expiry(site: &Site, service: &Service) {
    let inner = random_digest();
    let (before, start) = (sent(site).await, closed_count(site).await);
    site.pause().await;
    let first = ask(&service.url, &inner).await.expect("the deposit is submitted");
    assert_eq!(ask(&service.url, &inner).await, Ok(first));
    assert_eq!(sent(site).await, before + 1);
    site.mock
        .run(|ledger| {
            ledger.clock_offset = EXPIRED_OFFSET;
            ledger.is_closing = true;
        })
        .await;
    let started = Instant::now();
    while ask(&service.url, &inner).await.is_ok() {
        assert!(started.elapsed() < WAIT_LIMIT, "an expired deposit stayed submitted");
        tokio::time::sleep(POLL).await;
    }
    assert_eq!(closed_count(site).await, start);
    site.mock.run(|ledger| ledger.clock_offset = 0).await;
    let second = paid(site, service, &inner).await;
    assert_ne!(first, second);
    assert_eq!(deposits_of(site, &inner).await, 1);
}

async fn check_trouble(site: &Site, setup: &Setup, service: Service) -> Service {
    let id = account(&service).await;
    let inner = random_digest();
    let before = sent(site).await;
    site.mock.run(|ledger| ledger.lost_replies = 1).await;
    paid(site, &service, &inner).await;
    assert_eq!(sent(site).await, before + 1);
    site.mock.run(|ledger| ledger.busy_replies = 1).await;
    paid(site, &service, &random_digest()).await;

    check_locked_journal(site, setup, &service).await;
    check_expiry(site, &service).await;

    let inner = random_digest();
    let start = closed_count(site).await;
    site.pause().await;
    ask(&service.url, &inner).await.expect("the deposit is submitted");
    let (drained, balance) = (id.clone(), NEARLY_EMPTY_STROOPS);
    site.mock.run(move |ledger| ledger.set_balance(&drained, balance)).await;
    site.resume().await;
    wait_closed(site, start + 1).await;
    assert!(!closed_since(site, start).await[0].is_success);
    let started = Instant::now();
    while ask(&service.url, &inner).await.is_ok() && deposits_of(site, &inner).await == 0 {
        assert!(started.elapsed() < WAIT_LIMIT, "a failed deposit stayed submitted");
        tokio::time::sleep(POLL).await;
    }
    let started = Instant::now();
    while deposits_of(site, &inner).await == 0 {
        assert!(started.elapsed() < WAIT_LIMIT, "a failed deposit was not paid again");
        let _ = ask(&service.url, &inner).await;
        tokio::time::sleep(POLL).await;
    }
    assert_eq!(deposits_of(site, &inner).await, 1);

    let (before, inner) = (sent(site).await, random_digest());
    site.mock.run(|ledger| ledger.is_down = true).await;
    assert_eq!(ask(&service.url, &inner).await, Err(ErrorCode::Unavailable));
    assert_eq!(status(&service).await.err(), Some(ErrorCode::Unavailable));
    site.mock.run(|ledger| ledger.is_down = false).await;
    assert_eq!(sent(site).await, before);
    let transaction = paid(site, &service, &inner).await;

    let waiting = random_digest();
    let start = closed_count(site).await;
    site.pause().await;
    let submitted = ask(&service.url, &waiting).await;
    service.kill().await;
    let service = setup.start(site).await;
    assert!(service.log().contains("resumed 1 unfinished deposits"));
    site.resume().await;
    wait_closed(site, start + 1).await;
    assert_eq!(ask(&service.url, &waiting).await, submitted);
    assert_eq!(
        ask(&service.url, &inner).await,
        Ok(transaction),
        "a restart forgot a deposit"
    );
    assert!(service.terminate().await.success());

    for suffix in ["", "-wal", "-shm"] {
        let path = format!("{}{suffix}", setup.journal_file.display());
        let _ = std::fs::remove_file(path);
    }
    let before = sent(site).await;
    let service = setup.start(site).await;
    assert_eq!(ask(&service.url, &inner).await, Err(ErrorCode::DuplicateCommitment));
    assert_eq!(sent(site).await, before, "a lost journal pays again");
    service
}

async fn check_balance(site: &Site, service: &Service) {
    let id = account(service).await;
    let set_balance = async |balance: i64| {
        let id = id.clone();
        site.mock.run(move |ledger| ledger.set_balance(&id, balance)).await;
    };
    set_balance(LOW_STROOPS).await;
    let started = Instant::now();
    loop {
        let id = id.clone();
        if site.mock.run(move |ledger| ledger.balance(&id)).await == LOW_STROOPS + FRIENDBOT_STROOPS {
            break;
        }
        assert!(started.elapsed() < WAIT_LIMIT, "a low balance was not topped up");
        tokio::time::sleep(POLL).await;
    }
    site.mock.run(|ledger| ledger.is_friendbot_down = true).await;
    set_balance(NEARLY_EMPTY_STROOPS).await;
    let (before, inner) = (sent(site).await, random_digest());
    assert_eq!(ask(&service.url, &inner).await, Err(ErrorCode::Unavailable));
    assert_eq!(status(service).await.expect("status is served").remaining, 0);
    assert_eq!(sent(site).await, before);
    site.mock.run(|ledger| ledger.is_friendbot_down = false).await;
    paid(site, service, &inner).await;
    assert!(status(service).await.expect("status is served").remaining > 0);
}

async fn check_limits(site: &Site) {
    let refuses = async |service: &Service| {
        let before = sent(site).await;
        assert_eq!(ask(&service.url, &random_digest()).await, Err(ErrorCode::RateLimited));
        assert_eq!(sent(site).await, before);
    };
    let setup = Setup::new(site, "client", |policy| {
        policy["deposits_per_day"] = json!({ "client": 2, "total": 100 });
    });
    let service = setup.start(site).await;
    let inner = random_digest();
    let transaction = paid(site, &service, &inner).await;
    paid(site, &service, &random_digest()).await;
    refuses(&service).await;
    site.mock.run(|ledger| ledger.is_down = true).await;
    refuses(&service).await;
    site.mock.run(|ledger| ledger.is_down = false).await;
    assert_eq!(ask(&service.url, &inner).await, Ok(transaction));
    service.kill().await;

    let setup = Setup::new(site, "total", |policy| {
        policy["deposits_per_day"] = json!({ "client": 100, "total": 2 });
    });
    let service = setup.start(site).await;
    for left in [1, 0] {
        paid(site, &service, &random_digest()).await;
        assert_eq!(status(&service).await.expect("status is served").remaining, left);
    }
    refuses(&service).await;
    service.kill().await;
    let service = setup.start(site).await;
    refuses(&service).await;
    service.kill().await;

    let setup = Setup::new(site, "requests", |policy| {
        policy["requests_per_minute"] = json!({ "client": 3, "total": 100 });
        policy["waiting"] = json!(1);
    });
    let service = setup.start(site).await;
    let start = closed_count(site).await;
    site.pause().await;
    ask(&service.url, &random_digest())
        .await
        .expect("the deposit is submitted");
    refuses(&service).await;
    site.resume().await;
    wait_closed(site, start + 1).await;
    let mut refusals = 0;
    for _ in 0..4 {
        refusals += usize::from(status(&service).await == Err(ErrorCode::RateLimited));
    }
    assert!(refusals >= 2, "{refusals}");
    service.kill().await;
}

async fn check_clients(site: &Site) {
    let mut setup = Setup::new(site, "clients", |policy| {
        policy["deposits_per_day"] = json!({ "client": 1, "total": 100 });
    });
    setup.client_address = "x-real-ip";
    let service = setup.start(site).await;
    let ask_as = async |named: &[&str]| {
        let count = closed_count(site).await;
        let reply = post_as(&service.url, FAUCET_PATH, body(&random_digest()), named).await;
        let answer = reply.answer::<FaucetResponse>().map(|_| ());
        if answer.is_ok() {
            wait_closed(site, count + 1).await;
        }
        answer
    };
    for client in ["203.0.113.7", "198.51.100.9", "2001:db8:1::1"] {
        assert_eq!(ask_as(&[client]).await, Ok(()), "{client}");
        assert_eq!(ask_as(&[client]).await, Err(ErrorCode::RateLimited), "{client}");
    }
    assert_eq!(ask_as(&["2001:db8:1::2"]).await, Err(ErrorCode::RateLimited));
    assert!(!service.log().contains("203.0.113.7"));
    service.kill().await;
}

pub async fn check(site: &Site) {
    check_startup(site).await;
    let setup = Setup::new(site, "faucet", |_| {});
    let service = setup.start(site).await;
    check_hostile_requests(site, &service).await;
    check_deposits(site, &service).await;
    check_boundary(site, &service).await;
    let service = check_trouble(site, &setup, service).await;
    check_balance(site, &service).await;
    assert!(service.terminate().await.success());
    check_limits(site).await;
    check_clients(site).await;
}
