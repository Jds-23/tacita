use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::spawn;

use api::encoding::{Amount, Hex32, HexBytes, encode_hex};
use api::indexer::EventsResponse;
use api::pool::{DepositCall, EventBody, PoolEvent, SpendCall};
use serde_json::{Value, json};
use stellar_xdr::{
    AccountEntry, AccountEntryExt, AccountId, Hash, HostFunction, Int128Parts, InvokeContractArgs, LedgerEntryData,
    Limits, OperationBody, PublicKey, ReadXdr, ScAddress, ScBytes, ScMap, ScMapEntry, ScSymbol, ScVal, ScVec,
    SequenceNumber, SorobanAuthorizationEntry, SorobanAuthorizedFunction, SorobanAuthorizedInvocation,
    SorobanCredentials, SorobanResources, SorobanTransactionData, SorobanTransactionDataExt, String32, Thresholds,
    TransactionEnvelope, Uint256, VecM, WriteXdr,
};

use crate::pool::{ADAPTER, RELAYER, SimulatedPool};

pub const UNRELATED_TRANSACTION: Hex32 = Hex32([0xab; 32]);
const INVENTED_NULLIFIERS: [Hex32; 2] = [Hex32([1; 32]), Hex32([2; 32])];
pub const ESCAPE: char = '\u{1b}';

const QUOTE_LEDGERS: u32 = 100;
const SHORT_QUOTE_LEDGERS: u32 = 10;
const LEDGER_SHIFT: u32 = 32;
const DELAY_VIEWS: u32 = 2;

#[derive(Clone, Copy, PartialEq)]
pub enum Relayer {
    Executes,
    ExecutesAndRefuses,
    Lies,
    Refuses,
    ExecutesEarlierLater,
    LandsFirst,
    LandsFirstAfterExpiry,
    OutlivesRetry,
    LandsAndDenies,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Authorization {
    Expected,
    LargerTransfer,
    ExtraTransfer,
    NestedCall,
    Missing,
}

pub struct State {
    pub pool: SimulatedPool,
    pub relayer: Relayer,
    pub authorization: Authorization,
    pub received: Vec<SpendCall>,
    pub sent: usize,
    pub oldest_ledger: u32,
    pub ledgers_per_view: u32,
    pub delayed: Option<(u32, SpendCall)>,
    pub hidden: bool,
    pub falsified: bool,
    pub poisoned: bool,
}

#[derive(Clone)]
pub struct Service {
    state: Arc<Mutex<State>>,
    pub url: String,
}

impl Service {
    pub fn start(pool: SimulatedPool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("port");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        let state = Arc::new(Mutex::new(State {
            pool,
            relayer: Relayer::Executes,
            authorization: Authorization::Expected,
            received: Vec::new(),
            sent: 0,
            oldest_ledger: 0,
            ledgers_per_view: 0,
            delayed: None,
            hidden: false,
            falsified: false,
            poisoned: false,
        }));
        let shared = Arc::clone(&state);
        spawn(move || {
            for stream in listener.incoming().flatten() {
                let state = Arc::clone(&shared);
                spawn(move || serve(stream, &state));
            }
        });
        Self { state, url }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("state")
    }
}

fn encode(value: &impl WriteXdr) -> String {
    value.to_xdr_base64(Limits::none()).expect("small value")
}

fn symbol(name: &str) -> ScSymbol {
    ScSymbol::try_from(name).expect("short name")
}

fn bytes(value: &[u8]) -> ScVal {
    ScVal::Bytes(ScBytes(value.to_vec().try_into().expect("small value")))
}

fn list(values: Vec<ScVal>) -> ScVal {
    ScVal::Vec(Some(ScVec(values.try_into().expect("short list"))))
}

fn digests(values: &[Hex32]) -> ScVal {
    list(values.iter().map(|value| bytes(&value.0)).collect())
}

fn contract(text: &str) -> ScAddress {
    text.parse().expect("address")
}

fn event(event: &PoolEvent) -> Value {
    let amount = |value: &Amount| ScVal::U64(value.0);
    let (topics, mut fields) = match &event.body {
        EventBody::Deposit {
            asset,
            amount: deposited,
            inner,
            commitment,
        } => (
            vec![ScVal::Symbol(symbol("deposit")), ScVal::U32(*asset)],
            vec![
                ("amount", amount(deposited)),
                ("inner", bytes(&inner.0)),
                ("commitment", bytes(&commitment.0)),
            ],
        ),
        EventBody::Transfer {
            nullifiers,
            commitments,
            envelopes,
        } => (
            vec![ScVal::Symbol(symbol("transfer"))],
            vec![
                ("nullifiers", digests(nullifiers)),
                ("commitments", digests(commitments)),
                (
                    "envelopes",
                    list(envelopes.iter().map(|envelope| bytes(&envelope.0)).collect()),
                ),
            ],
        ),
        EventBody::Withdraw {
            nullifiers,
            commitments,
            asset,
            withdrawal,
            fee,
            recipient,
        } => (
            vec![ScVal::Symbol(symbol("withdraw")), ScVal::U32(*asset)],
            vec![
                ("nullifiers", digests(nullifiers)),
                ("commitments", digests(commitments)),
                ("withdrawal", amount(withdrawal)),
                ("fee", amount(fee)),
                ("recipient", ScVal::Address(contract(recipient))),
            ],
        ),
        EventBody::Swap {
            nullifiers,
            commitments,
            asset_in,
            asset_out,
            withdrawal,
            fee,
            got,
            inner_out,
        } => (
            vec![
                ScVal::Symbol(symbol("swap")),
                ScVal::U32(*asset_in),
                ScVal::U32(*asset_out),
            ],
            vec![
                ("nullifiers", digests(nullifiers)),
                ("commitments", digests(commitments)),
                ("withdrawal", amount(withdrawal)),
                ("fee", amount(fee)),
                ("got", amount(got)),
                ("inner_out", bytes(&inner_out.0)),
            ],
        ),
    };
    fields.push(("first_index", ScVal::U32(event.first_leaf)));
    fields.sort_by_key(|(name, _)| *name);
    let entries: Vec<ScMapEntry> = fields
        .into_iter()
        .map(|(name, val)| ScMapEntry {
            key: ScVal::Symbol(symbol(name)),
            val,
        })
        .collect();
    json!({
        "topic": topics.iter().map(encode).collect::<Vec<_>>(),
        "value": encode(&ScVal::Map(Some(ScMap(entries.try_into().expect("short map"))))),
        "ledger": event.ledger,
        "txHash": encode_hex(&event.transaction.0),
    })
}

fn invocation(envelope: &str) -> ([u8; 32], InvokeContractArgs, Vec<SorobanAuthorizationEntry>) {
    let envelope = TransactionEnvelope::from_xdr_base64(envelope, Limits::none()).expect("transaction");
    let TransactionEnvelope::Tx(envelope) = envelope else {
        panic!("unexpected envelope");
    };
    let stellar_xdr::MuxedAccount::Ed25519(Uint256(source)) = envelope.tx.source_account else {
        panic!("unexpected source");
    };
    let [operation] = envelope.tx.operations.as_slice() else {
        panic!("unexpected operations");
    };
    let OperationBody::InvokeHostFunction(call) = &operation.body else {
        panic!("unexpected operation");
    };
    let HostFunction::InvokeContract(arguments) = &call.host_function else {
        panic!("unexpected function");
    };
    (source, arguments.clone(), call.auth.to_vec())
}

fn authorized(call: InvokeContractArgs, nested: Vec<SorobanAuthorizedInvocation>) -> SorobanAuthorizedInvocation {
    SorobanAuthorizedInvocation {
        function: SorobanAuthorizedFunction::ContractFn(call),
        sub_invocations: nested.try_into().expect("short list"),
    }
}

fn authorization(call: &InvokeContractArgs, kind: Authorization) -> Vec<String> {
    let ScVal::U64(amount) = call.args[2] else {
        panic!("deposit amount");
    };
    let transfer = |amount: u64| InvokeContractArgs {
        contract_address: contract(ADAPTER),
        function_name: symbol("transfer"),
        args: vec![
            call.args[0].clone(),
            ScVal::Address(call.contract_address.clone()),
            ScVal::I128(Int128Parts { hi: 0, lo: amount }),
        ]
        .try_into()
        .expect("three arguments"),
    };
    let leaf = |amount: u64| authorized(transfer(amount), Vec::new());
    let nested = match kind {
        Authorization::Expected => vec![leaf(amount)],
        Authorization::LargerTransfer => vec![leaf(amount + 1)],
        Authorization::ExtraTransfer => vec![leaf(amount), leaf(1)],
        Authorization::NestedCall => vec![authorized(transfer(amount), vec![leaf(1)])],
        Authorization::Missing => return Vec::new(),
    };
    vec![encode(&SorobanAuthorizationEntry {
        credentials: SorobanCredentials::SourceAccount,
        root_invocation: authorized(call.clone(), nested),
    })]
}

fn resources() -> String {
    encode(&SorobanTransactionData {
        ext: SorobanTransactionDataExt::V0,
        resources: SorobanResources {
            footprint: stellar_xdr::LedgerFootprint {
                read_only: VecM::default(),
                read_write: VecM::default(),
            },
            instructions: 1,
            disk_read_bytes: 0,
            write_bytes: 0,
        },
        resource_fee: 1,
    })
}

fn simulate(state: &mut State, request: &Value) -> Value {
    let (_, call, _) = invocation(request["params"]["transaction"].as_str().expect("transaction"));
    let function = call.function_name.0.to_utf8_string_lossy();
    let (value, auth) = match function.as_str() {
        "next_index" => {
            state.pool.ledger += state.ledgers_per_view;
            state.execute_delayed();
            (ScVal::U32(state.pool.next_index()), Vec::new())
        }
        "root" => (bytes(&state.pool.batch(0).root.0), Vec::new()),
        "deposit" => (
            ScVal::U32(state.pool.next_index()),
            authorization(&call, state.authorization),
        ),
        _ => {
            return json!({"error": format!("{ESCAPE}[2Jhost says Error(Contract, #15)"), "latestLedger": state.pool.ledger});
        }
    };
    json!({
        "results": [{"xdr": encode(&value), "auth": auth}],
        "latestLedger": state.pool.ledger,
        "transactionData": resources(),
        "minResourceFee": "1",
    })
}

fn send(state: &mut State, request: &Value) -> Value {
    let (_, call, auth) = invocation(request["params"]["transaction"].as_str().expect("transaction"));
    assert_eq!(auth.len(), 1);
    let [_, ScVal::U32(asset), ScVal::U64(amount), ScVal::Bytes(inner)] = call.args.as_slice() else {
        panic!("only deposits are sent directly");
    };
    let deposit = DepositCall {
        asset: *asset,
        amount: Amount(*amount),
        inner: Hex32(inner.0.as_slice().try_into().expect("32 bytes")),
    };
    state.sent += 1;
    state.pool.deposit(&deposit).expect("deposit is accepted");
    json!({"status": "PENDING"})
}

fn account(source: [u8; 32]) -> LedgerEntryData {
    LedgerEntryData::Account(AccountEntry {
        account_id: AccountId(PublicKey::PublicKeyTypeEd25519(Uint256(source))),
        balance: 1,
        seq_num: SequenceNumber(1),
        num_sub_entries: 0,
        inflation_dest: None,
        flags: 0,
        home_domain: String32::default(),
        thresholds: Thresholds([1, 0, 0, 0]),
        signers: VecM::default(),
        ext: AccountEntryExt::V0,
    })
}

fn rpc(state: &mut State, request: &Value) -> Value {
    let latest = state.pool.ledger;
    if state.poisoned {
        return json!({"error": {"code": -1, "message": format!("{ESCAPE}[2Jtrust me{ESCAPE}]0;x")}});
    }
    let result = match request["method"].as_str().expect("method") {
        "getHealth" => json!({"latestLedger": latest, "oldestLedger": state.oldest_ledger}),
        "getLatestLedger" => json!({"sequence": latest}),
        "simulateTransaction" => simulate(state, request),
        "sendTransaction" => send(state, request),
        "getTransaction" => json!({"status": "SUCCESS", "ledger": latest, "resultXdr": ""}),
        "getLedgerEntries" => {
            let key = request["params"]["keys"][0].as_str().expect("key");
            let stellar_xdr::LedgerKey::Account(key) =
                stellar_xdr::LedgerKey::from_xdr_base64(key, Limits::none()).expect("key")
            else {
                panic!("unexpected key");
            };
            let PublicKey::PublicKeyTypeEd25519(Uint256(source)) = key.account_id.0;
            json!({"entries": [{"xdr": encode(&account(source))}]})
        }
        "getEvents" => {
            let start = request["params"]["startLedger"].as_u64().expect("start ledger");
            let events: Vec<Value> = state
                .pool
                .events
                .iter()
                .filter(|event| u64::from(event.ledger) >= start && event.ledger >= state.oldest_ledger)
                .map(|landed| {
                    let mut told = landed.clone();
                    if state.falsified
                        && let EventBody::Transfer { nullifiers, .. } = &mut told.body
                    {
                        *nullifiers = INVENTED_NULLIFIERS;
                    }
                    event(&told)
                })
                .collect();
            json!({"events": events, "latestLedger": latest, "cursor": format!("{}-0", u64::from(latest) << LEDGER_SHIFT)})
        }
        method => panic!("unexpected {method}"),
    };
    json!({"result": result})
}

impl State {
    fn execute_delayed(&mut self) {
        self.delayed = match self.delayed.take() {
            Some((0, call)) => {
                execute(self, &call);
                None
            }
            Some((views, call)) => Some((views - 1, call)),
            None => None,
        };
    }
}

fn execute(state: &mut State, call: &SpendCall) -> Hex32 {
    let accepted = state.pool.accept_proof(call).expect("well formed");
    state.pool.spend(&accepted).expect("the pool accepts the call");
    let transaction = state.pool.events.last().expect("event").transaction;
    state.pool.ledger += 1;
    transaction
}

fn submit(state: &mut State, body: &[u8]) -> (u16, Value) {
    let call: SpendCall = serde_json::from_slice(body).expect("spend call");
    state.received.push(call.clone());
    let refusal = (503, json!({"error": "unavailable"}));
    let duplicate = (409, json!({"error": "duplicate_commitment"}));
    match state.relayer {
        Relayer::Refuses => refusal,
        Relayer::Lies => (200, json!({"transaction": UNRELATED_TRANSACTION})),
        Relayer::Executes => (200, json!({"transaction": execute(state, &call)})),
        Relayer::ExecutesEarlierLater => {
            state.delayed = Some((DELAY_VIEWS, state.received[0].clone()));
            (409, json!({"error": "nullifier_pending"}))
        }
        Relayer::ExecutesAndRefuses => {
            execute(state, &call);
            refusal
        }
        Relayer::LandsAndDenies => {
            execute(state, &call);
            duplicate
        }
        Relayer::LandsFirst | Relayer::LandsFirstAfterExpiry | Relayer::OutlivesRetry => {
            match state.received.as_slice() {
                [_] => return duplicate,
                [first, _] => {
                    let first = first.clone();
                    if state.relayer != Relayer::OutlivesRetry {
                        execute(state, &first);
                    }
                    if state.relayer != Relayer::LandsFirst {
                        state.pool.ledger = call.spend().expiry_ledger + 1;
                    }
                    return duplicate;
                }
                _ => {}
            }
            (200, json!({"transaction": execute(state, &call)}))
        }
    }
}

fn indexed(state: &State, path: &str) -> Value {
    let from: u32 = path
        .split(['=', '&'])
        .nth(1)
        .and_then(|text| text.parse().ok())
        .expect("from");
    let mut events = state.pool.batch(from).events;
    if state.hidden {
        for event in &mut events {
            if let EventBody::Transfer { envelopes, .. } = &mut event.body {
                *envelopes = [HexBytes(vec![0; 1217]), HexBytes(vec![0; 1217])];
            }
        }
    }
    let response = EventsResponse {
        next_index: state.pool.next_index(),
        events,
    };
    serde_json::to_value(response).expect("json")
}

fn answer(state: &mut State, path: &str, body: &[u8]) -> (u16, Value) {
    match path {
        "/v1/quote" => {
            let is_retry = !state.received.is_empty();
            let ledgers = match state.relayer {
                Relayer::LandsFirstAfterExpiry | Relayer::OutlivesRetry if is_retry => SHORT_QUOTE_LEDGERS,
                _ => QUOTE_LEDGERS,
            };
            let quote = json!({"relayer": RELAYER, "fee": "0", "expiry_ledger": state.pool.ledger + ledgers});
            (200, quote)
        }
        "/v1/submit" => submit(state, body),
        path if path.starts_with("/v1/events") => (200, indexed(state, path)),
        _ => (200, rpc(state, &serde_json::from_slice(body).expect("RPC request"))),
    }
}

fn serve(stream: TcpStream, state: &Mutex<State>) {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    if reader.read_line(&mut first).unwrap_or(0) == 0 {
        return;
    }
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("header");
        if line.trim().is_empty() {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().expect("length");
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).expect("body");
    let path = first.split(' ').nth(1).expect("path");
    let (status, value) = answer(&mut state.lock().expect("state"), path, &body);
    let text = value.to_string();
    let mut stream = reader.into_inner();
    let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
        text.len()
    );
}

pub fn network(passphrase: &str) -> Hash {
    use sha2::{Digest as _, Sha256};
    Hash(Sha256::digest(passphrase.as_bytes()).into())
}
