use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

use api::ErrorCode;
use api::encoding::{Amount, Hex32, HexBytes, encode_hex};
use api::pool::SpendCall;
use api::relayer::{QUOTE_PATH, SUBMIT_PATH};
use reqwest::Method;
use serde_json::{Value, json};
use services::xdr::{OperationBody, ScVal, SorobanAuthorizedFunction, SorobanCredentials};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::http::{post, post_as, quote, request, submit};
use crate::ledger::{Authorization, Closed};
use crate::process::Service;
use crate::world::{
    ENVELOPE_BYTES, Key, PROOF_BYTES, SWAP_RATE, Site, TOKEN, Terms, XLM, binary, random_digest, secret, shipped_policy,
};

const CHANNELS: u8 = 2;
const CHUNK_LEAVES: u32 = 64;
const LEAVES_IN_FLIGHT: u32 = CHANNELS as u32 * 3;
pub const SPEND: u64 = 50_000_000;
pub const NOTE: u64 = 1_000_000_000;
const WAIT_LIMIT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(20);
const EXPIRED_OFFSET: u64 = 400;
const TRANSACTION_LIMIT: usize = 132_096;
const PRIVATE_MODE: u32 = 0o600;
const EXPOSED_MODE: u32 = 0o644;

pub struct Setup {
    pub key: Key,
    secret_file: PathBuf,
    policy_file: PathBuf,
    sponsor_file: PathBuf,
    journal_file: PathBuf,
    pub policy: Value,
    client_address: &'static str,
}

fn test_policy() -> Value {
    let mut policy = shipped_policy();
    policy["channels"] = json!(CHANNELS);
    for limit in ["quotes_per_minute", "submissions_per_minute"] {
        policy[limit] = json!({ "client": 1000, "total": 1000 });
    }
    policy
}

impl Setup {
    pub async fn new(site: &Site, name: &str, change: impl FnOnce(&mut Value)) -> Self {
        let key = Key::new();
        key.hide("relayer key");
        for index in 0..CHANNELS {
            key.channel(index).hide("channel key");
        }
        let mut policy = test_policy();
        change(&mut policy);
        let file = |suffix: &str| site.directory.join(format!("{name}-{suffix}"));
        let setup = Self {
            secret_file: file("secret"),
            policy_file: file("policy.json"),
            sponsor_file: file("state/sponsor.json"),
            journal_file: file("journal.sqlite"),
            key,
            policy,
            client_address: "peer",
        };
        std::fs::write(&setup.secret_file, setup.key.secret()).expect("secret file");
        setup.set_mode(PRIVATE_MODE);
        std::fs::write(&setup.policy_file, setup.policy.to_string()).expect("policy file");
        let id = setup.key.id();
        site.mock.run(move |ledger| ledger.fund(&id)).await;
        setup
    }

    fn set_mode(&self, mode: u32) {
        std::fs::set_permissions(&self.secret_file, std::fs::Permissions::from_mode(mode)).expect("file mode");
    }

    pub async fn try_start(&self, site: &Site) -> Result<Service, String> {
        let environment = [
            ("TACITA_DEPLOYMENT", site.deployment.display().to_string()),
            ("TACITA_RPC_URL", site.rpc_url()),
            ("TACITA_CLIENT_ADDRESS", self.client_address.to_owned()),
            ("TACITA_RELAYER_LISTEN", "127.0.0.1:0".to_owned()),
            ("TACITA_RELAYER_POLICY", self.policy_file.display().to_string()),
            ("TACITA_RELAYER_SECRET_FILE", self.secret_file.display().to_string()),
            ("TACITA_RELAYER_JOURNAL", self.journal_file.display().to_string()),
            ("TACITA_RELAYER_SPONSOR_FILE", self.sponsor_file.display().to_string()),
        ];
        Service::try_start(&binary("relayer"), &site.log_path("relayer"), &environment).await
    }

    pub async fn start(&self, site: &Site) -> Service {
        self.try_start(site)
            .await
            .unwrap_or_else(|error| panic!("relayer: {error}"))
    }

    fn sponsored(&self) -> u64 {
        let text = std::fs::read_to_string(&self.sponsor_file).expect("sponsor file");
        let state: Value = serde_json::from_str(&text).expect("sponsor state");
        state["stroops"].as_u64().expect("stroops")
    }
}

pub async fn terms(service: &Service, body: &str) -> Terms {
    let quote = quote(&service.url, body).await.expect("quote is served");
    Terms {
        relayer: quote.relayer,
        fee: quote.fee.0,
        expiry_ledger: quote.expiry_ledger,
    }
}

pub async fn withdraw_terms(service: &Service) -> Terms {
    terms(service, r#"{"operation":"withdraw","asset":1}"#).await
}

async fn swap_terms(service: &Service) -> Terms {
    terms(service, r#"{"operation":"swap","asset":1}"#).await
}

pub async fn sent(site: &Site) -> usize {
    site.mock.run(|ledger| ledger.statistics.sent).await
}

pub async fn wait_sent(site: &Site, count: usize) {
    let started = std::time::Instant::now();
    while sent(site).await < count {
        assert!(started.elapsed() < WAIT_LIMIT, "no transaction was sent");
        tokio::time::sleep(POLL).await;
    }
}

pub async fn closed_since(site: &Site, start: usize) -> Vec<Closed> {
    site.mock.run(move |ledger| ledger.closed[start..].to_vec()).await
}

pub async fn closed_count(site: &Site) -> usize {
    site.mock.run(|ledger| ledger.closed.len()).await
}

fn spawn_submit(service: &Service, call: &SpendCall) -> tokio::task::JoinHandle<Result<Hex32, ErrorCode>> {
    let (url, call) = (service.url.clone(), call.clone());
    tokio::spawn(async move { submit(&url, &call).await })
}

pub async fn land(site: &Site, service: &Service, call: &SpendCall) -> Hex32 {
    let submitted = submit(&service.url, call)
        .await
        .unwrap_or_else(|code| panic!("the call was refused: {code:?}, {}", service.log()));
    wait_landed(site, call).await;
    submitted
}

pub async fn wait_landed(site: &Site, call: &SpendCall) -> String {
    let started = std::time::Instant::now();
    loop {
        let proof = call.spend().proof.0.clone();
        let landed = site.mock.run(move |ledger| {
            let mut closed = ledger.closed.iter();
            closed
                .find(|closed| closed.is_success && closed.proof() == Some(proof.as_slice()))
                .map(|closed| closed.hash.clone())
        });
        if let Some(hash) = landed.await {
            return hash;
        }
        assert!(started.elapsed() < WAIT_LIMIT, "the call did not land");
        tokio::time::sleep(POLL).await;
    }
}

pub async fn wait_closed(site: &Site, count: usize) {
    let started = std::time::Instant::now();
    while closed_count(site).await < count {
        assert!(started.elapsed() < WAIT_LIMIT, "no transaction was closed");
        tokio::time::sleep(POLL).await;
    }
}

pub async fn settled(service: &Service, call: &SpendCall) -> Result<Hex32, ErrorCode> {
    let started = std::time::Instant::now();
    loop {
        let answer = submit(&service.url, call).await;
        if answer != Err(ErrorCode::NullifierPending) {
            return answer;
        }
        assert!(started.elapsed() < WAIT_LIMIT, "the first call stayed pending");
        tokio::time::sleep(POLL).await;
    }
}

pub async fn rival(site: &Site, terms: &Terms, call: &SpendCall) -> SpendCall {
    let mut rival = site.withdraw(terms, XLM, SPEND, &site.user.address()).await;
    rival.spend_mut().nullifiers[1] = call.spend().nullifiers[0];
    site.proven(rival)
}

fn check_transaction(site: &Site, setup: &Setup, closed: &Closed, call: &SpendCall) {
    let relayer = services::xdr::ScAddress::Account(setup.key.id());
    let operations = closed.transaction.operations.as_slice();
    let [operation] = operations else {
        panic!("one operation per transaction");
    };
    let source = operation
        .source_account
        .as_ref()
        .expect("relayer is the operation source");
    assert_eq!(source.to_string(), relayer.to_string());
    assert_ne!(closed.transaction.source_account.to_string(), relayer.to_string());
    let OperationBody::InvokeHostFunction(invocation) = &operation.body else {
        panic!("not a contract call");
    };
    let [authorization] = invocation.auth.as_slice() else {
        panic!("one authorization per transaction");
    };
    assert!(matches!(authorization.credentials, SorobanCredentials::SourceAccount));
    assert!(authorization.root_invocation.sub_invocations.is_empty());
    let SorobanAuthorizedFunction::ContractFn(approved) = &authorization.root_invocation.function else {
        panic!("a contract call is authorized");
    };
    assert_eq!(approved.contract_address.to_string(), site.pool);
    let [ScVal::Bytes(argument)] = approved.args.as_slice() else {
        panic!("exactly one argument is authorized");
    };
    assert_eq!(argument.as_slice(), site.approval(call));
    assert_eq!(closed.proof(), Some(call.spend().proof.0.as_slice()));
    assert!(closed.bytes < PROOF_BYTES + (8 << 10) && closed.bytes < TRANSACTION_LIMIT);
    let services::xdr::Preconditions::V2(conditions) = &closed.transaction.cond else {
        panic!("transactions expire");
    };
    let last = conditions.ledger_bounds.as_ref().expect("ledger bounds").max_ledger;
    assert_eq!(last, call.spend().expiry_ledger + 1);
    assert!(conditions.time_bounds.is_some());
}

pub async fn check_startup(site: &Site) {
    let setup = Setup::new(site, "startup", |_| {}).await;
    let refused = async |expected: &str| match setup.try_start(site).await {
        Ok(_) => panic!("relayer started, expected: {expected}"),
        Err(error) => {
            assert!(error.contains(expected), "{error:?} lacks {expected:?}");
            assert!(!error.contains("panicked"), "{error}");
        }
    };
    setup.set_mode(EXPOSED_MODE);
    refused("readable by other users").await;
    setup.set_mode(PRIVATE_MODE);
    let broken = format!("{}X", setup.key.secret());
    std::fs::write(&setup.secret_file, broken).expect("secret file");
    refused("not a Stellar secret key").await;
    std::fs::write(&setup.secret_file, setup.key.secret()).expect("secret file");

    let write_policy = |policy: &Value| std::fs::write(&setup.policy_file, policy.to_string()).expect("policy file");
    for (name, value) in [
        ("channels", json!(0)),
        ("channels", json!(33)),
        ("channel_minimum_stroops", json!(11_000_000)),
        ("channel_target_stroops", json!(1)),
        ("stroops_per_whole_asset", json!({ "1": 0 })),
        ("quote_ledgers", json!(4)),
        ("quotes_per_minute", json!({ "client": 0, "total": 1 })),
        ("unknown", json!(1)),
    ] {
        let mut policy = setup.policy.clone();
        policy[name] = value;
        write_policy(&policy);
        refused("policy").await;
    }
    write_policy(&setup.policy);

    site.mock.run(|ledger| ledger.is_other_network = true).await;
    refused("another network").await;
    site.mock.run(|ledger| ledger.is_other_network = false).await;
    let deployment = std::fs::read_to_string(&site.deployment).expect("deployment");
    let mainnet = deployment.replace("Test SDF Network ; September 2015", "Public Global Stellar Network");
    std::fs::write(&site.deployment, mainnet).expect("deployment");
    refused("only testnet").await;
    std::fs::write(&site.deployment, deployment).expect("deployment");

    let id = setup.key.id();
    site.mock.run(move |ledger| ledger.remove_account(&id)).await;
    refused("fund it first").await;

    let path = site.directory.join("created-secret");
    let create = || {
        std::process::Command::new(binary("relayer"))
            .arg("create-secret")
            .arg(&path)
            .output()
            .expect("relayer runs")
    };
    let output = create();
    assert!(output.status.success());
    let text = std::fs::read_to_string(&path).expect("created secret");
    secret("created key", text.clone());
    let mode = std::fs::metadata(&path).expect("created secret").permissions().mode();
    assert_eq!(mode & 0o777, PRIVATE_MODE);
    let printed = String::from_utf8(output.stdout).expect("text");
    assert!(printed.trim().starts_with('G') && printed.trim().len() == 56 && !printed.contains(&text));
    assert!(!create().status.success(), "an existing secret was replaced");
    assert_eq!(std::fs::read_to_string(&path).expect("created secret"), text);
}

async fn check_quotes(site: &Site, setup: &Setup, service: &Service) {
    let ledger = site.sequence().await;
    let price = |name: &str, asset: &str| {
        let fee = setup.policy["fee_stroops"][name].as_u64().expect("fee");
        let value = setup.policy["stroops_per_whole_asset"][asset].as_u64().expect("value");
        (fee * 10_000_000).div_ceil(value)
    };
    for (body, fee) in [
        (r#"{"operation":"transfer"}"#, 0),
        (r#"{"operation":"withdraw","asset":1}"#, price("withdraw", "1")),
        (r#"{"operation":"withdraw","asset":2}"#, price("withdraw", "2")),
        (r#"{"operation":"swap","asset":1}"#, price("swap", "1")),
        (r#"{"operation":"swap","asset":2}"#, price("swap", "2")),
    ] {
        let terms = terms(service, body).await;
        assert_eq!(terms.fee, fee, "{body}");
        assert_eq!(terms.relayer, setup.key.address());
        let length = setup.policy["quote_ledgers"].as_u64().expect("length") as u32;
        assert!((ledger + length - 10..ledger + length + 20).contains(&terms.expiry_ledger));
    }
    let oversized = format!(r#"{{"operation":"transfer"{}}}"#, " ".repeat(4096));
    for (body, code) in [
        ("", ErrorCode::MalformedRequest),
        ("{", ErrorCode::MalformedRequest),
        ("[]", ErrorCode::MalformedRequest),
        (r#"{"operation":"mint","asset":1}"#, ErrorCode::MalformedRequest),
        (r#"{"operation":"swap"}"#, ErrorCode::MalformedRequest),
        (r#"{"operation":"swap","asset":-1}"#, ErrorCode::MalformedRequest),
        (
            r#"{"operation":"swap","asset":4294967296}"#,
            ErrorCode::MalformedRequest,
        ),
        (
            r#"{"operation":"swap","asset":1,"amount":"5"}"#,
            ErrorCode::MalformedRequest,
        ),
        (r#"{"operation":"withdraw","asset":0}"#, ErrorCode::UnsupportedAsset),
        (r#"{"operation":"withdraw","asset":3}"#, ErrorCode::UnsupportedAsset),
        (&oversized, ErrorCode::MalformedRequest),
    ] {
        assert_eq!(quote(&service.url, body).await.err(), Some(code), "{body}");
    }
    check_transport(&service.url, SUBMIT_PATH, Method::GET, "POST").await;
    check_transport(&service.url, QUOTE_PATH, Method::DELETE, "POST").await;
}

pub async fn check_transport(service: &str, path: &str, wrong: Method, right: &str) {
    let url = format!("{service}{path}");
    let is_malformed = |text: &str| text == r#"{"error":"malformed_request"}"#;
    let reply = request(wrong, &url, None).await;
    assert!(reply.status == 405 && is_malformed(&reply.text), "{}", reply.text);
    let reply = request(Method::GET, &format!("{url}/other"), None).await;
    assert!(reply.status == 404 && is_malformed(&reply.text), "{}", reply.text);
    let preflight = reqwest::Client::new()
        .request(Method::OPTIONS, &url)
        .header("origin", "https://wallet.example")
        .header("access-control-request-method", right)
        .header("access-control-request-headers", "content-type")
        .send()
        .await
        .expect("preflight is answered");
    assert!(preflight.status().is_success());
    let header = |name: &str| preflight.headers()[name].to_str().expect("text").to_ascii_lowercase();
    assert!(header("access-control-allow-methods").contains(&right.to_ascii_lowercase()));
    assert!(header("access-control-allow-headers").contains("content-type"));
}

async fn check_spends(site: &Site, setup: &Setup, service: &Service) -> SpendCall {
    let relayer = setup.key.address();
    let recipient = site.user.address();
    let call = site
        .transfer(&terms(service, r#"{"operation":"transfer"}"#).await)
        .await;
    let start = closed_count(site).await;
    let hash = land(site, service, &call).await;
    let closed = closed_since(site, start).await;
    let [transfer] = closed.as_slice() else {
        panic!("one transaction per call");
    };
    assert_eq!(transfer.hash, encode_hex(&hash.0));
    check_transaction(site, setup, transfer, &call);

    for asset in [XLM, TOKEN] {
        let body = format!(r#"{{"operation":"withdraw","asset":{asset}}}"#);
        let terms = terms(service, &body).await;
        let before = [
            site.balance(asset, &relayer).await,
            site.balance(asset, &recipient).await,
        ];
        let call = site.withdraw(&terms, asset, SPEND, &recipient).await;
        let start = closed_count(site).await;
        land(site, service, &call).await;
        check_transaction(site, setup, &closed_since(site, start).await[0], &call);
        assert_eq!(site.balance(asset, &relayer).await, before[0] + terms.fee);
        assert_eq!(site.balance(asset, &recipient).await, before[1] + SPEND - terms.fee);
    }

    let terms = swap_terms(service).await;
    let before = [site.balance(XLM, &relayer).await, site.balance(TOKEN, &site.pool).await];
    let swap = site.swap(&terms, SPEND).await;
    let start = closed_count(site).await;
    land(site, service, &swap).await;
    check_transaction(site, setup, &closed_since(site, start).await[0], &swap);
    assert_eq!(site.balance(XLM, &relayer).await, before[0] + terms.fee);
    assert_eq!(
        site.balance(TOKEN, &site.pool).await,
        before[1] + (SPEND - terms.fee) * SWAP_RATE
    );
    call
}

async fn check_hostile_calls(site: &Site, service: &Service, spent: &SpendCall) {
    let terms = swap_terms(service).await;
    let recipient = site.user.address();
    let transfer = site.transfer(&terms).await;
    let withdraw = site.withdraw(&terms, XLM, SPEND, &recipient).await;
    let swap = site.swap(&terms, SPEND).await;
    let mut cases: Vec<(&str, SpendCall, ErrorCode)> = Vec::new();
    let mut change = |name, call: &SpendCall, code, edit: &dyn Fn(&mut SpendCall)| {
        let mut call = call.clone();
        edit(&mut call);
        cases.push((name, call, code));
    };
    let malformed = ErrorCode::MalformedRequest;
    let sequence = site.sequence().await;
    for (name, base) in [("transfer", &transfer), ("withdraw", &withdraw), ("swap", &swap)] {
        change(name, base, malformed, &|call| {
            call.spend_mut().proof = HexBytes(Vec::new())
        });
        change(name, base, malformed, &|call| {
            call.spend_mut().proof = HexBytes(vec![1; 121 << 10]);
        });
        change(name, base, malformed, &|call| call.spend_mut().root = Hex32([0xff; 32]));
        change(name, base, malformed, &|call| {
            call.spend_mut().nullifiers[1] = Hex32([0xff; 32]);
        });
        change(name, base, malformed, &|call| {
            call.spend_mut().nullifiers[1] = call.spend().nullifiers[0];
        });
        change(name, base, malformed, &|call| {
            call.spend_mut().relayer = site.user.address()
        });
        change(name, base, malformed, &|call| call.spend_mut().relayer = String::new());
        change(name, base, malformed, &|call| call.spend_mut().expiry_ledger = u32::MAX);
        change(name, base, malformed, &|call| call.spend_mut().fee = Amount(u64::MAX));
        change(name, base, ErrorCode::DuplicateCommitment, &|call| {
            call.spend_mut().commitments[1] = call.spend().commitments[0];
        });
        change(name, base, ErrorCode::Expired, &|call| {
            call.spend_mut().expiry_ledger = 0
        });
        change(name, base, ErrorCode::SimulationFailed, &|call| {
            call.spend_mut().proof.0[0] ^= 1;
        });
        change(name, base, ErrorCode::SimulationFailed, &|call| {
            call.spend_mut().expiry_ledger -= 1;
        });
        change(name, base, ErrorCode::SimulationFailed, &|call| {
            call.spend_mut().commitments[0] = random_digest();
        });
    }
    change("transfer amount", &transfer, malformed, &|call| {
        call.spend_mut().withdrawal = Amount(1)
    });
    change("transfer asset", &transfer, malformed, &|call| {
        call.spend_mut().asset = 1
    });
    change("transfer envelope", &transfer, malformed, &|call| {
        if let SpendCall::Transfer { envelopes, .. } = call {
            envelopes[1].0.truncate(ENVELOPE_BYTES - 1);
        }
    });
    change("swapped envelopes", &transfer, ErrorCode::SimulationFailed, &|call| {
        if let SpendCall::Transfer { envelopes, .. } = call {
            envelopes.swap(0, 1);
        }
    });
    for base in [&withdraw, &swap] {
        change("fee", base, ErrorCode::FeeTooLow, &|call| {
            call.spend_mut().fee = Amount(1)
        });
        change("fee above amount", base, malformed, &|call| {
            call.spend_mut().withdrawal = call.spend().fee;
        });
        for asset in [0, 3, u32::MAX] {
            change("asset", base, ErrorCode::UnsupportedAsset, &|call| {
                call.spend_mut().asset = asset;
            });
        }
        change("more than held", base, ErrorCode::SimulationFailed, &|call| {
            call.spend_mut().withdrawal = Amount(u64::MAX);
        });
    }
    let set_recipient = |text: String| {
        move |call: &mut SpendCall| {
            if let SpendCall::Withdraw { recipient, .. } = call {
                recipient.clone_from(&text);
            }
        }
    };
    let muxed = "MA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJUAAAAAAAAAAAACJUQ";
    for text in ["", "GABC", &setup_secret_like(), muxed, &site.pool] {
        change("recipient", &withdraw, malformed, &set_recipient(text.to_owned()));
    }
    let thief = set_recipient(Key::new().address());
    change("stolen withdrawal", &withdraw, ErrorCode::SimulationFailed, &thief);
    let mut change_order = |name, code, edit: &dyn Fn(&mut api::pool::Order)| {
        change(name, &swap, code, &|call| {
            if let SpendCall::Swap { order, .. } = call {
                edit(order);
            }
        });
    };
    change_order("adapter", malformed, &|order| order.adapter.clone_from(&site.pair));
    change_order("same asset", malformed, &|order| order.asset_out = XLM);
    change_order("unknown asset", ErrorCode::UnsupportedAsset, &|order| {
        order.asset_out = 9
    });
    change_order("no minimum", malformed, &|order| order.minimum_out = Amount(0));
    change_order("output", malformed, &|order| order.inner_out = Hex32([0xff; 32]));
    for route in [
        &[][..],
        &[XLM],
        &[TOKEN, XLM],
        &[XLM, XLM],
        &[XLM, TOKEN, XLM, TOKEN, TOKEN],
    ] {
        change_order("route", malformed, &|order| order.route = site.route(route));
    }
    change_order("partial route", malformed, &|order| {
        order.route.0.pop();
    });
    change_order("stolen swap", ErrorCode::SimulationFailed, &|order| {
        order.inner_out = random_digest();
    });
    let reproved = |call: &SpendCall, edit: &dyn Fn(&mut SpendCall)| {
        let mut call = call.clone();
        edit(&mut call);
        site.proven(call)
    };
    cases.push((
        "unknown root",
        reproved(&transfer, &|call| call.spend_mut().root = random_digest()),
        ErrorCode::UnknownRoot,
    ));
    cases.push((
        "ledger passed",
        reproved(&transfer, &|call| call.spend_mut().expiry_ledger = sequence - 1),
        ErrorCode::Expired,
    ));
    cases.push((
        "price",
        reproved(&swap, &|call| {
            if let SpendCall::Swap { order, .. } = call {
                order.minimum_out = Amount(SPEND * SWAP_RATE);
            }
        }),
        ErrorCode::SimulationFailed,
    ));
    let known = spent.spend().commitments[1];
    let used = spent.spend().nullifiers[1];
    cases.push((
        "known commitment",
        reproved(&withdraw, &|call| call.spend_mut().commitments[0] = known),
        ErrorCode::DuplicateCommitment,
    ));
    cases.push((
        "used nullifier",
        reproved(&withdraw, &|call| call.spend_mut().nullifiers[0] = used),
        ErrorCode::NullifierSpent,
    ));

    let before = sent(site).await;
    for (name, call, code) in &cases {
        assert_eq!(submit(&service.url, call).await, Err(*code), "{name}");
    }
    let text = serde_json::to_string(&transfer).expect("call serializes");
    let proof = encode_hex(&transfer.spend().proof.0);
    let texts = [
        String::new(),
        "null".to_owned(),
        text[..text.len() / 2].to_owned(),
        text.replacen("\"withdrawal\":\"0\"", "\"withdrawal\":0", 1),
        text.replacen("\"withdrawal\":\"0\"", "\"withdrawal\":\"00\"", 1),
        text.replacen("\"withdrawal\":\"0\"", "\"withdrawal\":\"18446744073709551616\"", 1),
        text.replacen("\"operation\":\"transfer\"", "\"operation\":\"deposit\"", 1),
        text.replacen("\"operation\":\"transfer\"", "\"operation\":\"withdraw\"", 1),
        text.replacen(
            "\"operation\":\"transfer\"",
            "\"operation\":\"transfer\",\"extra\":1",
            1,
        ),
        text.replacen(&proof, &proof.to_uppercase(), 1),
        text.replacen(&proof, &proof[1..], 1),
        "[".repeat(100_000),
        " ".repeat(400_000),
    ];
    for body in texts {
        let label: String = body.chars().take(80).collect();
        let answer = post(&service.url, SUBMIT_PATH, body).await.answer::<Value>();
        assert_eq!(answer, Err(malformed), "{label}");
    }
    assert_eq!(sent(site).await, before, "a hostile call was sent");
    land(site, service, &transfer).await;
}

fn setup_secret_like() -> String {
    Key::new().secret()
}

async fn check_authorizations(site: &Site, service: &Service) {
    let terms = withdraw_terms(service).await;
    let before = sent(site).await;
    for authorization in [
        Authorization::Missing,
        Authorization::Repeated,
        Authorization::OtherArgument,
        Authorization::WholeCall,
    ] {
        site.mock.run(move |ledger| ledger.authorization = authorization).await;
        let call = site.withdraw(&terms, XLM, SPEND, &site.user.address()).await;
        assert_eq!(submit(&service.url, &call).await, Err(ErrorCode::SimulationFailed));
    }
    site.mock
        .run(|ledger| ledger.authorization = Authorization::Honest)
        .await;
    assert_eq!(sent(site).await, before);
}

async fn check_duplicates(site: &Site, service: &Service) {
    let terms = withdraw_terms(service).await;
    let recipient = site.user.address();
    let call = site.withdraw(&terms, XLM, SPEND, &recipient).await;
    let (before, closed) = (sent(site).await, closed_count(site).await);
    site.pause().await;
    let copies: Vec<_> = (0..12).map(|_| spawn_submit(service, &call)).collect();
    let mut hashes = BTreeSet::new();
    for copy in copies {
        hashes.insert(copy.await.expect("request ends").expect("the call is submitted"));
    }
    assert_eq!(closed_count(site).await, closed, "submitted is not confirmed");
    let thief = rival(site, &terms, &call).await;
    assert_eq!(submit(&service.url, &thief).await, Err(ErrorCode::NullifierPending));
    let mut copied = site.withdraw(&terms, XLM, SPEND, &recipient).await;
    copied.spend_mut().commitments[1] = call.spend().commitments[0];
    assert_eq!(
        submit(&service.url, &site.proven(copied)).await,
        Err(ErrorCode::DuplicateCommitment)
    );
    site.resume().await;
    let landed = wait_landed(site, &call).await;
    assert_eq!(settled(service, &thief).await, Err(ErrorCode::NullifierSpent));
    hashes.insert(submit(&service.url, &call).await.expect("a repeated call is answered"));
    assert_eq!(hashes.len(), 1);
    assert!(hashes.iter().all(|hash| encode_hex(&hash.0) == landed));
    assert_eq!(sent(site).await, before + 1);
}

async fn check_channels(site: &Site, setup: &Setup, service: &Service) {
    let terms = withdraw_terms(service).await;
    let start = closed_count(site).await;
    let mut calls = Vec::new();
    for _ in 0..6 {
        calls.push(site.withdraw(&terms, XLM, SPEND, &site.user.address()).await);
    }
    let answers: Vec<_> = calls.iter().map(|call| spawn_submit(service, call)).collect();
    for answer in answers {
        answer.await.expect("request ends").expect("the call is submitted");
    }
    for call in &calls {
        wait_landed(site, call).await;
    }
    let closed = closed_since(site, start).await;
    assert_eq!(closed.len(), 6);
    assert!(closed.iter().all(|entry| entry.is_success));
    let mut used = 0;
    for index in 0..CHANNELS {
        let channel = services::xdr::ScAddress::Account(setup.key.channel(index).id()).to_string();
        let sequences: Vec<_> = closed
            .iter()
            .filter(|entry| entry.transaction.source_account.to_string() == channel)
            .map(|entry| entry.transaction.seq_num.0)
            .collect();
        assert!(sequences.windows(2).all(|pair| pair[1] == pair[0] + 1));
        used += usize::from(!sequences.is_empty());
    }
    assert_eq!(used, usize::from(CHANNELS));
}

pub async fn check_requests(site: &Site) {
    for asset in [XLM, TOKEN] {
        site.deposit(asset, NOTE).await;
    }
    let setup = Setup::new(site, "requests", |_| {}).await;
    let service = setup.start(site).await;
    assert!(service.log().contains(&format!("after {} operations", CHANNELS + 1)));
    let slow = tokio::spawn(slow_request(service.url.clone(), SUBMIT_PATH));
    check_quotes(site, &setup, &service).await;
    let spent = check_spends(site, &setup, &service).await;
    check_duplicates(site, &service).await;
    check_channels(site, &setup, &service).await;
    check_authorizations(site, &service).await;
    check_hostile_calls(site, &service, &spent).await;
    slow.await.expect("a slow request is refused");
    assert!(service.terminate().await.success());
    let service = setup.start(site).await;
    assert!(service.log().contains("after 0 operations"));
    service.kill().await;
}

pub async fn slow_request(url: String, path: &str) {
    let address = url.strip_prefix("http://").expect("local URL");
    let mut stream = tokio::net::TcpStream::connect(address).await.expect("connection");
    let head = format!("POST {path} HTTP/1.1\r\nhost: {address}\r\ncontent-length: 1000\r\n\r\n{{");
    stream.write_all(head.as_bytes()).await.expect("head is sent");
    let mut answer = vec![0; 1024];
    let read = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut answer));
    let length = read.await.expect("a slow body is refused").expect("answer");
    let text = String::from_utf8_lossy(&answer[..length]);
    assert!(text.starts_with("HTTP/1.1 400"), "{text}");
}

async fn fill_to(site: &Site, offset: u32) {
    let current = site.next_index().await % CHUNK_LEAVES;
    for _ in 0..(offset + CHUNK_LEAVES - current) % CHUNK_LEAVES {
        site.deposit(XLM, SPEND).await;
    }
    assert_eq!(site.next_index().await % CHUNK_LEAVES, offset);
}

async fn current_terms(site: &Site, service: &Service) -> Terms {
    let ledger = site.mock.run(|ledger| ledger.sequence).await;
    let started = std::time::Instant::now();
    loop {
        let terms = swap_terms(service).await;
        if terms.expiry_ledger > ledger + CHUNK_LEAVES {
            return terms;
        }
        assert!(started.elapsed() < WAIT_LIMIT, "the relayer does not follow the ledger");
        tokio::time::sleep(POLL).await;
    }
}

async fn check_boundary(site: &Site, service: &Service) {
    fill_to(site, CHUNK_LEAVES - LEAVES_IN_FLIGHT - 1).await;
    let terms = current_terms(site, service).await;
    site.pause().await;
    let call = site.swap(&terms, SPEND).await;
    let start = closed_count(site).await;
    let first = submit(&service.url, &call).await.expect("the call is submitted");
    for _ in 0..=LEAVES_IN_FLIGHT {
        site.deposit(XLM, SPEND).await;
    }
    assert_eq!(site.next_index().await % CHUNK_LEAVES, 0);
    site.resume().await;
    let landed = wait_landed(site, &call).await;
    let closed = closed_since(site, start).await;
    let [failed, repeated] = closed.as_slice() else {
        panic!("expected a failed and a repeated transaction, not {}", closed.len());
    };
    assert!(!failed.is_success && repeated.is_success);
    assert_eq!(failed.hash, encode_hex(&first.0));
    assert_eq!(repeated.hash, landed);
    assert_eq!(failed.proof(), repeated.proof());
    let last = submit(&service.url, &call).await.expect("a repeated call is answered");
    assert_eq!(encode_hex(&last.0), landed);

    fill_to(site, CHUNK_LEAVES - 4).await;
    let terms = current_terms(site, service).await;
    site.pause().await;
    let call = site.swap(&terms, SPEND).await;
    let start = closed_count(site).await;
    submit(&service.url, &call).await.expect("the call is submitted");
    for _ in 0..3 {
        site.deposit(XLM, SPEND).await;
    }
    site.resume().await;
    wait_landed(site, &call).await;
    let failures = site.mock.run(|ledger| ledger.failures.clone()).await;
    let count = closed_since(site, start).await.len();
    assert_eq!(count, 1, "the next chunk was not reserved: {failures:?}");
}

async fn check_failures(site: &Site, setup: &Setup, service: &Service) {
    let terms = swap_terms(service).await;
    let start = closed_count(site).await;
    site.pause().await;
    let swap = site.swap(&terms, SPEND).await;
    submit(&service.url, &swap).await.expect("the call is submitted");
    let other = rival(site, &terms, &swap).await;
    assert_eq!(submit(&service.url, &other).await, Err(ErrorCode::NullifierPending));
    site.withhold(SPEND).await;
    site.resume().await;
    wait_closed(site, start + 1).await;
    assert_eq!(final_answer(service, &swap).await, Err(ErrorCode::SimulationFailed));
    let closed = closed_since(site, start).await;
    assert!(closed.len() == 1 && !closed[0].is_success);
    site.withhold(0).await;
    settled(service, &other)
        .await
        .expect("a failed call frees its nullifiers");
    wait_landed(site, &other).await;

    let (before, start) = (sent(site).await, closed_count(site).await);
    site.pause().await;
    let call = site.withdraw(&terms, XLM, SPEND, &site.user.address()).await;
    submit(&service.url, &call).await.expect("the call is submitted");
    site.apply(&call).await.expect("the call lands in another way first");
    site.resume().await;
    wait_closed(site, start + 1).await;
    assert_eq!(final_answer(service, &call).await, Err(ErrorCode::NullifierSpent));
    assert_eq!(sent(site).await, before + 1);

    let (start, sponsored) = (closed_count(site).await, setup.sponsored());
    site.pause().await;
    let transfer = site.transfer(&terms).await;
    submit(&service.url, &transfer).await.expect("the call is submitted");
    assert!(setup.sponsored() > sponsored);
    let other = rival(site, &terms, &transfer).await;
    assert_eq!(submit(&service.url, &other).await, Err(ErrorCode::NullifierPending));
    site.mock
        .run(|ledger| {
            ledger.clock_offset = EXPIRED_OFFSET;
            ledger.is_closing = true;
        })
        .await;
    let started = std::time::Instant::now();
    while setup.sponsored() != sponsored {
        assert!(started.elapsed() < WAIT_LIMIT, "an expired transfer was not refunded");
        tokio::time::sleep(POLL).await;
    }
    assert_eq!(closed_count(site).await, start);
    site.mock.run(|ledger| ledger.clock_offset = 0).await;
    settled(service, &other)
        .await
        .expect("an expired call frees its nullifiers");
    wait_landed(site, &other).await;
}

async fn final_answer(service: &Service, call: &SpendCall) -> Result<Hex32, ErrorCode> {
    let started = std::time::Instant::now();
    loop {
        let answer = submit(&service.url, call).await;
        if answer.is_err() {
            return answer;
        }
        assert!(started.elapsed() < WAIT_LIMIT, "the failed call stayed submitted");
        tokio::time::sleep(POLL).await;
    }
}

pub async fn wait_idle(setup: &Setup) {
    let started = std::time::Instant::now();
    let journal = rusqlite::Connection::open(&setup.journal_file).expect("journal opens");
    loop {
        let unfinished: u32 = journal
            .query_row("SELECT count(*) FROM calls WHERE state < 2", [], |row| row.get(0))
            .expect("journal is readable");
        if unfinished == 0 {
            return;
        }
        assert!(started.elapsed() < WAIT_LIMIT, "a landed call was not followed");
        tokio::time::sleep(POLL).await;
    }
}

async fn check_network_trouble(site: &Site, setup: &Setup, service: &Service) {
    let terms = withdraw_terms(service).await;
    let recipient = site.user.address();
    let before = sent(site).await;
    site.mock.run(|ledger| ledger.lost_replies = 1).await;
    land(site, service, &site.withdraw(&terms, XLM, SPEND, &recipient).await).await;
    assert_eq!(sent(site).await, before + 1);

    site.mock.run(|ledger| ledger.busy_replies = 1).await;
    land(site, service, &site.withdraw(&terms, XLM, SPEND, &recipient).await).await;

    let channels: Vec<_> = (0..CHANNELS).map(|index| setup.key.channel(index).id()).collect();
    site.mock
        .run(move |ledger| channels.iter().for_each(|channel| ledger.skip_sequence(channel)))
        .await;
    land(site, service, &site.withdraw(&terms, XLM, SPEND, &recipient).await).await;

    wait_idle(setup).await;
    let before = sent(site).await;
    site.mock.run(|ledger| ledger.is_down = true).await;
    assert_eq!(
        submit(&service.url, &call_like(site, &terms)).await,
        Err(ErrorCode::Unavailable)
    );
    site.mock.run(|ledger| ledger.is_down = false).await;
    assert_eq!(sent(site).await, before);
    land(site, service, &site.withdraw(&terms, XLM, SPEND, &recipient).await).await;
}

fn call_like(site: &Site, terms: &Terms) -> SpendCall {
    let spend = api::pool::Spend {
        proof: HexBytes(vec![1; 64]),
        root: random_digest(),
        nullifiers: [random_digest(), random_digest()],
        commitments: [random_digest(), random_digest()],
        withdrawal: Amount(SPEND),
        asset: XLM,
        expiry_ledger: terms.expiry_ledger,
        relayer: terms.relayer.clone(),
        fee: Amount(terms.fee),
    };
    SpendCall::Withdraw {
        spend,
        recipient: site.user.address(),
    }
}

async fn check_restarts(site: &Site, setup: &Setup, service: Service) {
    let recipient = site.user.address();
    let terms = withdraw_terms(&service).await;
    let start = closed_count(site).await;
    site.pause().await;
    let call = site.withdraw(&terms, XLM, SPEND, &recipient).await;
    submit(&service.url, &call).await.expect("the call is submitted");
    let resume = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        site.resume().await;
    };
    let (status, ()) = tokio::join!(service.terminate(), resume);
    assert!(status.success());
    assert_eq!(
        closed_since(site, start).await.len(),
        1,
        "a stopping relayer left its work"
    );

    let service = setup.start(site).await;
    assert!(service.log().contains("resumed 0 unfinished calls"));
    let start = closed_count(site).await;
    site.pause().await;
    let call = site.withdraw(&terms, XLM, SPEND, &recipient).await;
    let hash = submit(&service.url, &call).await;
    assert!(hash.is_ok());
    service.kill().await;
    let service = setup.start(site).await;
    assert!(service.log().contains("resumed 1 unfinished calls"));
    assert_eq!(submit(&service.url, &call).await, hash, "a restart forgot the call");
    let other = rival(site, &terms, &call).await;
    assert_eq!(submit(&service.url, &other).await, Err(ErrorCode::NullifierPending));
    site.resume().await;
    wait_landed(site, &call).await;
    assert_eq!(settled(&service, &other).await, Err(ErrorCode::NullifierSpent));
    service.kill().await;
    let service = setup.start(site).await;
    assert_eq!(submit(&service.url, &call).await, hash);
    assert_eq!(submit(&service.url, &other).await, Err(ErrorCode::NullifierSpent));
    assert_eq!(closed_since(site, start).await.len(), 1);

    let (before, start) = (sent(site).await, closed_count(site).await);
    site.pause().await;
    site.mock.run(|ledger| ledger.lost_replies = 1).await;
    let call = site.withdraw(&terms, XLM, SPEND, &recipient).await;
    let unanswered = spawn_submit_raw(&service, &call);
    wait_sent(site, before + 1).await;
    service.kill().await;
    unanswered.await.expect("request ends");
    let service = setup.start(site).await;
    let repeated = spawn_submit(&service, &call);
    let other = rival(site, &terms, &call).await;
    assert_eq!(submit(&service.url, &other).await, Err(ErrorCode::NullifierPending));
    site.resume().await;
    let hash = repeated.await.expect("request ends").expect("the lost call is found");
    assert_eq!(wait_landed(site, &call).await, encode_hex(&hash.0));
    assert_eq!(closed_since(site, start).await.len(), 1);
    land(site, &service, &site.withdraw(&terms, XLM, SPEND, &recipient).await).await;
    let mode = std::fs::metadata(&setup.journal_file)
        .expect("journal")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, PRIVATE_MODE);
    service.kill().await;
}

fn spawn_submit_raw(service: &Service, call: &SpendCall) -> tokio::task::JoinHandle<()> {
    let url = format!("{}{SUBMIT_PATH}", service.url);
    let body = serde_json::to_string(call).expect("call serializes");
    tokio::spawn(async move {
        let _ = reqwest::Client::new().post(url).body(body).send().await;
    })
}

pub async fn check_trouble(site: &Site) {
    site.deposit(XLM, NOTE * 2).await;
    let setup = Setup::new(site, "trouble", |_| {}).await;
    let service = setup.start(site).await;
    check_boundary(site, &service).await;
    check_failures(site, &setup, &service).await;
    check_network_trouble(site, &setup, &service).await;
    check_restarts(site, &setup, service).await;
}

async fn check_clients(site: &Site) {
    let limited = Err(ErrorCode::RateLimited);
    let mut setup = Setup::new(site, "clients", |policy| {
        for limit in ["quotes_per_minute", "submissions_per_minute"] {
            policy[limit] = json!({ "client": 1, "total": 100 });
        }
    })
    .await;
    let ask = async |service: &Service, path: &str, named: &[&str]| {
        let body = r#"{"operation":"transfer"}"#;
        let answer = post_as(&service.url, path, body, named).await.answer::<Value>();
        answer.map(|_| ())
    };
    setup.client_address = "x-real-ip";
    let service = setup.start(site).await;
    for (path, admitted) in [(QUOTE_PATH, Ok(())), (SUBMIT_PATH, Err(ErrorCode::MalformedRequest))] {
        for client in ["203.0.113.7", "198.51.100.9"] {
            assert_eq!(ask(&service, path, &[client]).await, admitted, "{client}");
            assert_eq!(ask(&service, path, &[client]).await, limited, "{client}");
        }
        assert_eq!(ask(&service, path, &[]).await, admitted);
        let unnamed: [&[&str]; 4] = [
            &[],
            &["unknown"],
            &["192.0.2.1, 192.0.2.2"],
            &["192.0.2.1", "192.0.2.2"],
        ];
        for named in unnamed {
            assert_eq!(ask(&service, path, named).await, limited, "{named:?}");
        }
    }
    service.kill().await;

    setup.client_address = "peer";
    let service = setup.start(site).await;
    assert_eq!(ask(&service, QUOTE_PATH, &["203.0.113.7"]).await, Ok(()));
    assert_eq!(
        ask(&service, QUOTE_PATH, &["198.51.100.9"]).await,
        limited,
        "an untrusted header was believed"
    );
    service.kill().await;

    setup.client_address = "x-forwarded-for";
    match setup.try_start(site).await {
        Ok(_) => panic!("the relayer started with an unknown client address setting"),
        Err(error) => assert!(error.contains("TACITA_CLIENT_ADDRESS"), "{error}"),
    }
}

pub async fn check_limits(site: &Site) {
    check_clients(site).await;
    site.deposit(XLM, NOTE).await;
    let setup = Setup::new(site, "sponsor", |policy| {
        policy["sponsored_stroops_per_day"] = json!(2_500_000);
    })
    .await;
    let service = setup.start(site).await;
    let terms = withdraw_terms(&service).await;
    land(site, &service, &site.transfer(&terms).await).await;
    let spent = setup.sponsored();
    let fee = site
        .mock
        .run(|ledger| u64::from(ledger.closed.last().expect("transfer").transaction.fee))
        .await;
    assert_eq!(spent, fee);
    let refused = site.transfer(&terms).await;
    assert_eq!(
        submit(&service.url, &refused).await,
        Err(ErrorCode::RateLimited),
        "{fee}"
    );
    service.kill().await;
    let service = setup.start(site).await;
    assert_eq!(
        submit(&service.url, &refused).await,
        Err(ErrorCode::RateLimited),
        "a restart forgot the sponsored amount"
    );
    let paid = site.withdraw(&terms, XLM, SPEND, &site.user.address()).await;
    land(site, &service, &paid).await;
    assert_eq!(setup.sponsored(), spent);
    service.kill().await;

    let setup = Setup::new(site, "cost", |policy| {
        policy["maximum_cost_stroops"] = json!({ "transfer": 500_000, "withdraw": 500_000, "swap": 10_000_000 });
        policy["quotes_per_minute"] = json!({ "client": 5, "total": 100 });
        policy["submissions_per_minute"] = json!({ "client": 3, "total": 100 });
    })
    .await;
    let service = setup.start(site).await;
    let terms = swap_terms(&service).await;
    let before = sent(site).await;
    let transfer = site.transfer(&terms).await;
    let withdraw = site.withdraw(&terms, XLM, SPEND, &site.user.address()).await;
    for call in [&transfer, &withdraw] {
        assert_eq!(
            submit(&service.url, call).await,
            Err(ErrorCode::SimulationFailed),
            "a costly call was accepted"
        );
    }
    assert_eq!(sent(site).await, before);
    land(site, &service, &site.swap(&terms, SPEND).await).await;
    for body in [String::new(), serde_json::to_string(&transfer).expect("call")] {
        let answer = post(&service.url, SUBMIT_PATH, body).await.answer::<Value>();
        assert_eq!(answer, Err(ErrorCode::RateLimited));
    }
    let mut refusals = 0;
    for _ in 0..6 {
        match quote(&service.url, r#"{"operation":"transfer"}"#).await {
            Ok(_) => {}
            Err(code) => {
                assert_eq!(code, ErrorCode::RateLimited);
                refusals += 1;
            }
        }
    }
    assert!((1..=3).contains(&refusals), "{refusals}");
    service.kill().await;

    let setup = Setup::new(site, "funding", |_| {}).await;
    let service = setup.start(site).await;
    service.kill().await;
    let channel = setup.key.channel(0).id();
    let drained = channel.clone();
    site.mock
        .run(move |ledger| ledger.set_balance(&drained, 10_000_000))
        .await;
    let service = setup.start(site).await;
    assert!(service.log().contains("after 1 operations"));
    let target = setup.policy["channel_target_stroops"].as_i64().expect("target");
    assert_eq!(site.mock.run(move |ledger| ledger.balance(&channel)).await, target);
    service.kill().await;
}

pub async fn check_shipped_files(site: &Site) {
    let deployment = services::deployment::Deployment::load(&site.deployment).expect("the shipped deployment loads");
    deployment
        .context()
        .expect("the shipped deployment has valid addresses");
    let setup = Setup::new(site, "shipped", |policy| *policy = shipped_policy()).await;
    let service = setup.start(site).await;
    assert!(!deployment.assets.is_empty());
    for asset in &deployment.assets {
        for operation in ["withdraw", "swap"] {
            let body = format!(r#"{{"operation":"{operation}","asset":{}}}"#, asset.id);
            assert!(terms(&service, &body).await.fee > 0);
        }
    }
    service.kill().await;
    let database = site.directory.join("shipped.sqlite");
    let indexer = site
        .start_indexer(&database)
        .await
        .expect("the indexer reads the shipped deployment");
    indexer.kill().await;
}
