use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use services::deployment::TESTNET_PASSPHRASE;
use services::rpc::xdr_limits;
use services::xdr::{
    AccountEntry, AccountEntryExt, AccountId, ChangeTrustAsset, ConfigSettingEntry, ContractEvent, ContractEventBody,
    HostFunction, InvokeHostFunctionOp, InvokeHostFunctionResult, LedgerEntry, LedgerEntryData, LedgerEntryExt,
    LedgerKey, LedgerKeyAccount, MuxedAccount, OperationBody, OperationResult, OperationResultTr, Preconditions,
    PublicKey, ReadXdr, ScErrorType, ScVal, SequenceNumber, SorobanAuthorizationEntry, SorobanAuthorizedFunction,
    SorobanTransactionData, String32, Thresholds, Transaction, TransactionEnvelope, TransactionExt, TransactionResult,
    TransactionResultExt, TransactionResultResult, TrustLineAsset, TrustLineEntry, TrustLineEntryExt, WriteXdr,
};
use sha2::{Digest as _, Sha256};
use soroban_env_host::budget::Budget;
use soroban_env_host::e2e_invoke::{
    RecordingInvocationAuthMode, TtlLedgerEntryMeta, entry_size_for_rent, extract_rent_changes, invoke_host_function,
};
use soroban_env_host::fees::{TransactionResources, compute_rent_fee, compute_transaction_resource_fee};
use soroban_env_host::storage::{EntryWithLiveUntil, SnapshotSource, Storage};
use soroban_env_host::{Host, HostError, LedgerInfo, ModuleCache};
use soroban_simulation::NetworkConfig;
use soroban_simulation::simulation::{SimulationAdjustmentConfig, simulate_invoke_host_function_op};

pub const FIRST_LEDGER: u32 = 6_430_000;
pub const LEDGER_INSTRUCTIONS: u64 = 580_000_000;
const PROTOCOL: u32 = 30;
const BASE_RESERVE: u32 = 5_000_000;
const SETUP_LIFETIME: u32 = 2_000_000;
const MAXIMUM_TRANSACTION_BYTES: usize = 132_096;
const EVENT_LIMIT: usize = 10_000;
const LEDGER_SHIFT: u32 = 32;
const LEDGERS_PER_SCAN: u32 = 10_000;
const FUNDED_STROOPS: i64 = 100_000_000_000;
const LEDGER_SECONDS: u64 = 5;
const STATE_BYTES: u64 = 8_310_000_000;
const OTHER_PASSPHRASE: &str = "Public Global Stellar Network ; September 2015";

type Entries = BTreeMap<LedgerKey, EntryWithLiveUntil>;

struct Snapshot(Rc<Entries>);

impl SnapshotSource for Snapshot {
    fn get(&self, key: &Rc<LedgerKey>) -> Result<Option<EntryWithLiveUntil>, HostError> {
        Ok(self.0.get(key.as_ref()).cloned())
    }
}

struct Queued {
    hash: String,
    source: AccountId,
    transaction: Transaction,
}

struct Applied {
    ledger: u32,
    is_success: bool,
    result: String,
}

struct Rejection {
    outcome: InvokeHostFunctionResult,
    reason: String,
}

impl Closed {
    pub fn proof(&self) -> Option<&[u8]> {
        let OperationBody::InvokeHostFunction(operation) = &self.transaction.operations.first()?.body else {
            return None;
        };
        let HostFunction::InvokeContract(call) = &operation.host_function else {
            return None;
        };
        match call.args.first()? {
            ScVal::Map(Some(spend)) => match services::chain::field(spend, "proof")? {
                ScVal::Bytes(proof) => Some(proof.as_slice()),
                _ => None,
            },
            _ => None,
        }
    }
}

impl From<String> for Rejection {
    fn from(reason: String) -> Self {
        Self {
            outcome: InvokeHostFunctionResult::Trapped,
            reason,
        }
    }
}

impl From<&str> for Rejection {
    fn from(reason: &str) -> Self {
        reason.to_owned().into()
    }
}

impl From<HostError> for Rejection {
    fn from(error: HostError) -> Self {
        Self {
            outcome: if error.error.is_type(ScErrorType::Budget) {
                InvokeHostFunctionResult::ResourceLimitExceeded
            } else {
                InvokeHostFunctionResult::Trapped
            },
            reason: format!("{error:?}"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Authorization {
    Honest,
    Missing,
    Repeated,
    OtherArgument,
    WholeCall,
}

#[derive(Clone)]
pub struct Closed {
    pub hash: String,
    pub is_success: bool,
    pub transaction: Transaction,
    pub bytes: usize,
}

#[derive(Clone)]
pub struct StoredEvent {
    pub ledger: u32,
    pub contract: String,
    pub transaction: String,
    pub topics: Vec<ScVal>,
    pub value: ScVal,
}

#[derive(Default)]
pub struct Statistics {
    pub sent: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub simulations: usize,
    pub busy: usize,
}

#[derive(Clone)]
struct View {
    entries: Rc<Entries>,
    sequence: u32,
    events: usize,
}

pub struct Ledger {
    entries: Rc<Entries>,
    settings: NetworkConfig,
    modules: ModuleCache,
    pub sequence: u32,
    pub oldest: u32,
    pub is_closing: bool,
    pub events: Vec<StoredEvent>,
    pub statistics: Statistics,
    pub authorization: Authorization,
    pub other_root: Option<[u8; 32]>,
    pub is_down: bool,
    pub is_friendbot_down: bool,
    pub fundings: usize,
    pub is_other_network: bool,
    pub lost_replies: usize,
    pub busy_replies: usize,
    pub clock_offset: u64,
    pub altered_event: Option<usize>,
    pub closed: Vec<Closed>,
    pub failures: Vec<String>,
    pub is_recording: bool,
    views: Vec<View>,
    lag: u32,
    queue: VecDeque<Queued>,
    applied: HashMap<String, Applied>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock is after 1970")
        .as_secs()
}

pub fn network() -> [u8; 32] {
    Sha256::digest(TESTNET_PASSPHRASE.as_bytes()).into()
}

fn encode<T: WriteXdr>(value: &T) -> String {
    value.to_xdr_base64(xdr_limits()).expect("mock values encode")
}

fn bytes<T: WriteXdr>(value: &T) -> Vec<u8> {
    value.to_xdr(xdr_limits()).expect("mock values encode")
}

fn wrap(data: LedgerEntryData, sequence: u32) -> LedgerEntry {
    LedgerEntry {
        last_modified_ledger_seq: sequence,
        data,
        ext: LedgerEntryExt::V0,
    }
}

fn account_id(account: &MuxedAccount) -> AccountId {
    let key = match account {
        MuxedAccount::Ed25519(key) => key.clone(),
        MuxedAccount::MuxedEd25519(muxed) => muxed.ed25519.clone(),
    };
    AccountId(PublicKey::PublicKeyTypeEd25519(key))
}

fn account_key(account: &AccountId) -> LedgerKey {
    LedgerKey::Account(LedgerKeyAccount {
        account_id: account.clone(),
    })
}

fn result(fee: i64, outcome: TransactionResultResult) -> String {
    encode(&TransactionResult {
        fee_charged: fee,
        result: outcome,
        ext: TransactionResultExt::V0,
    })
}

fn compiler(settings: &NetworkConfig) -> Host {
    let budget = Budget::try_from_configs(
        u64::MAX,
        u64::MAX,
        settings.cpu_cost_params.clone(),
        settings.memory_cost_params.clone(),
    );
    Host::with_storage_and_budget(Storage::default(), budget.expect("compiler budget"))
}

impl Ledger {
    pub fn new(settings: &str) -> Self {
        let mut upgrade: Value = serde_json::from_str(settings).expect("network settings are JSON");
        let mut settings: Vec<ConfigSettingEntry> =
            serde_json::from_value(upgrade["updated_entry"].take()).expect("network settings are complete");
        settings.push(ConfigSettingEntry::LiveSorobanStateSizeWindow(
            vec![STATE_BYTES].try_into().expect("short window"),
        ));
        let entries: Entries = settings
            .into_iter()
            .map(|setting| {
                let data = LedgerEntryData::ConfigSetting(setting);
                (data.to_key(), (Rc::new(wrap(data, FIRST_LEDGER)), None))
            })
            .collect();
        let entries = Rc::new(entries);
        let settings =
            NetworkConfig::load_from_snapshot(&Snapshot(Rc::clone(&entries))).expect("network settings are complete");
        let modules = ModuleCache::new(&compiler(&settings)).expect("module cache");
        Self {
            entries,
            settings,
            modules,
            sequence: FIRST_LEDGER,
            oldest: FIRST_LEDGER - 1000,
            is_closing: true,
            events: Vec::new(),
            statistics: Statistics::default(),
            authorization: Authorization::Honest,
            other_root: None,
            is_down: false,
            is_friendbot_down: false,
            fundings: 0,
            is_other_network: false,
            lost_replies: 0,
            busy_replies: 0,
            clock_offset: 0,
            altered_event: None,
            closed: Vec::new(),
            failures: Vec::new(),
            is_recording: false,
            views: Vec::new(),
            lag: 0,
            queue: VecDeque::new(),
            applied: HashMap::new(),
        }
    }

    fn now(&self) -> u64 {
        now() + self.clock_offset
    }

    fn info(&self, sequence: u32) -> LedgerInfo {
        let mut info = LedgerInfo {
            protocol_version: PROTOCOL,
            sequence_number: sequence,
            timestamp: self.now(),
            network_id: network(),
            base_reserve: BASE_RESERVE,
            ..LedgerInfo::default()
        };
        self.settings.fill_config_fields_in_ledger_info(&mut info);
        info
    }

    fn put(&mut self, data: LedgerEntryData, live_until: Option<u32>) {
        let entry = Rc::new(wrap(data, self.sequence));
        Rc::make_mut(&mut self.entries).insert(entry.to_key(), (entry, live_until));
    }

    fn account(&self, id: &AccountId) -> Option<AccountEntry> {
        match &self.entries.get(&account_key(id))?.0.data {
            LedgerEntryData::Account(account) => Some(account.clone()),
            _ => None,
        }
    }

    pub fn balance(&self, id: &AccountId) -> i64 {
        self.account(id).map_or(0, |account| account.balance)
    }

    pub fn create_account(&mut self, id: &AccountId, balance: i64) {
        self.put(
            LedgerEntryData::Account(AccountEntry {
                account_id: id.clone(),
                balance,
                seq_num: SequenceNumber(i64::from(self.sequence) << 32),
                num_sub_entries: 0,
                inflation_dest: None,
                flags: 0,
                home_domain: String32::default(),
                thresholds: Thresholds([1, 0, 0, 0]),
                signers: Default::default(),
                ext: AccountEntryExt::V0,
            }),
            None,
        );
    }

    pub fn remove_account(&mut self, id: &AccountId) {
        Rc::make_mut(&mut self.entries).remove(&account_key(id));
    }

    pub fn set_balance(&mut self, id: &AccountId, balance: i64) {
        let mut account = self.account(id).expect("account exists");
        account.balance = balance;
        self.put(LedgerEntryData::Account(account), None);
    }

    pub fn skip_sequence(&mut self, id: &AccountId) {
        let mut account = self.account(id).expect("account exists");
        account.seq_num.0 += 1;
        self.put(LedgerEntryData::Account(account), None);
    }

    pub fn fund(&mut self, id: &AccountId) {
        self.create_account(id, FUNDED_STROOPS);
    }

    pub fn friendbot(&mut self, id: &AccountId) -> bool {
        if self.is_friendbot_down || self.balance(id) >= FUNDED_STROOPS {
            return false;
        }
        match self.account(id) {
            Some(account) => self.set_balance(id, account.balance + FUNDED_STROOPS),
            None => self.fund(id),
        }
        self.fundings += 1;
        true
    }

    pub fn invoke(&mut self, source: &AccountId, function: HostFunction) -> Result<ScVal, String> {
        let outcome = simulate_invoke_host_function_op(
            Rc::new(Snapshot(Rc::clone(&self.entries))),
            &self.settings,
            &SimulationAdjustmentConfig::no_adjustments(),
            &self.info(self.sequence + 1),
            function,
            RecordingInvocationAuthMode::recording(false, false),
            source,
            [0; 32],
            false,
        )
        .expect("mock network settings are valid");
        let value = outcome.invoke_result.map_err(|error| format!("{error:?}"))?;
        if outcome.modified_entries.is_empty() {
            return Ok(value);
        }
        self.sequence += 1;
        let live_until = self.sequence + SETUP_LIFETIME;
        let entries = Rc::make_mut(&mut self.entries);
        for change in outcome.modified_entries {
            match (change.state_before, change.state_after) {
                (_, Some(entry)) => {
                    let key = entry.to_key();
                    let lifetime = matches!(key, LedgerKey::ContractData(_) | LedgerKey::ContractCode(_));
                    entries.insert(key, (Rc::new(entry), lifetime.then_some(live_until)));
                }
                (Some(entry), None) => {
                    entries.remove(&entry.to_key());
                }
                (None, None) => {}
            }
        }
        let hash = Sha256::digest((self.events.len() as u64).to_be_bytes());
        self.record(&outcome.contract_events, &api::encoding::encode_hex(&hash));
        Ok(value)
    }

    fn record(&mut self, events: &[ContractEvent], transaction: &str) {
        for event in events {
            let ContractEventBody::V0(body) = &event.body;
            let Some(contract) = &event.contract_id else {
                continue;
            };
            self.events.push(StoredEvent {
                ledger: self.sequence,
                contract: contract.to_string(),
                transaction: transaction.to_owned(),
                topics: body.topics.to_vec(),
                value: body.data.clone(),
            });
        }
    }

    pub fn answer_behind(&mut self, lag: u32, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        let position = self.views.len().checked_sub(lag as usize);
        let Some(view) = position.and_then(|position| self.views.get(position)).cloned() else {
            return self.answer(method, params);
        };
        let entries = std::mem::replace(&mut self.entries, view.entries);
        let sequence = std::mem::replace(&mut self.sequence, view.sequence);
        let events = self.events.split_off(view.events);
        self.lag = sequence - view.sequence;
        let answer = self.answer(method, params);
        self.lag = 0;
        self.events.extend(events);
        self.sequence = sequence;
        self.entries = entries;
        answer
    }

    fn close_time(&self, sequence: u32) -> String {
        let age = u64::from(self.sequence + self.lag - sequence) * LEDGER_SECONDS;
        (self.now() - age).to_string()
    }

    pub fn answer(&mut self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        if self.is_down {
            return Err((-32603, "down".into()));
        }
        let passphrase = if self.is_other_network {
            OTHER_PASSPHRASE
        } else {
            TESTNET_PASSPHRASE
        };
        match method {
            "getNetwork" => Ok(json!({ "passphrase": passphrase, "protocolVersion": PROTOCOL })),
            "getLatestLedger" => Ok(json!({ "sequence": self.sequence, "protocolVersion": PROTOCOL })),
            "getHealth" => Ok(json!({
                "status": "healthy", "latestLedger": self.sequence, "oldestLedger": self.oldest,
                "ledgerRetentionWindow": self.sequence - self.oldest,
                "latestLedgerCloseTime": self.close_time(self.sequence),
                "oldestLedgerCloseTime": self.close_time(self.oldest),
            })),
            "getLedgerEntries" => self.ledger_entries(params),
            "getEvents" => self.get_events(params),
            "simulateTransaction" => self.simulate(params),
            "sendTransaction" => self.send(params),
            "getTransaction" => self.get_transaction(params),
            _ => Err((-32601, "method not found".into())),
        }
    }

    fn ledger_entries(&self, params: &Value) -> Result<Value, (i64, String)> {
        let keys = params["keys"].as_array().ok_or((-32602, "keys".to_owned()))?;
        let mut found = Vec::new();
        for key in keys {
            let text = key.as_str().unwrap_or_default();
            let decoded = LedgerKey::from_xdr_base64(text, xdr_limits()).map_err(|_| (-32602, "key".to_owned()))?;
            if let Some((entry, live_until)) = self.entries.get(&decoded) {
                let data = self.altered(entry.data.clone());
                found.push(json!({
                    "key": text, "xdr": encode(&data), "lastModifiedLedgerSeq": entry.last_modified_ledger_seq,
                    "liveUntilLedgerSeq": live_until,
                }));
            }
        }
        Ok(json!({ "entries": found, "latestLedger": self.sequence }))
    }

    fn altered(&self, mut data: LedgerEntryData) -> LedgerEntryData {
        if let (Some(root), LedgerEntryData::ContractData(entry)) = (self.other_root, &mut data)
            && let ScVal::Map(Some(map)) = &entry.val
        {
            let fields = map.iter().cloned().map(|mut field| {
                if let (ScVal::Symbol(name), ScVal::Bytes(value)) = (&field.key, &field.val)
                    && name.as_slice() == b"roots"
                {
                    let repeated = root.repeat(value.len() / root.len());
                    field.val = ScVal::Bytes(repeated.try_into().expect("same length"));
                }
                field
            });
            let fields: Vec<_> = fields.collect();
            entry.val = ScVal::Map(Some(services::xdr::ScMap(fields.try_into().expect("same size"))));
        }
        data
    }

    fn get_events(&self, params: &Value) -> Result<Value, (i64, String)> {
        let contract = params["filters"][0]["contractIds"][0].as_str().unwrap_or_default();
        let limit = params["pagination"]["limit"].as_u64().unwrap_or(100) as usize;
        if limit == 0 || limit > EVENT_LIMIT {
            return Err((-32602, "limit".into()));
        }
        let (first, position) = match params["pagination"]["cursor"].as_str() {
            Some(cursor) => {
                let (ledger, position) = cursor.split_once('-').ok_or((-32602, "cursor".to_owned()))?;
                let parse = |text: &str| text.parse::<u64>().map_err(|_| (-32602, "cursor".to_owned()));
                ((parse(ledger)? >> LEDGER_SHIFT) as u32, parse(position)? as usize)
            }
            None => (params["startLedger"].as_u64().unwrap_or(0) as u32, 0),
        };
        if first < self.oldest || first > self.sequence {
            let range = format!("{} - {}", self.oldest, self.sequence);
            return Err((-32600, format!("startLedger must be within the ledger range: {range}")));
        }
        let cursor = |ledger: u32, position: usize| format!("{}-{position}", u64::from(ledger) << LEDGER_SHIFT);
        let end = (self.sequence + 1).min(first.saturating_add(LEDGERS_PER_SCAN));
        let end = params["endLedger"].as_u64().map_or(end, |last| end.min(last as u32));
        let matching: Vec<_> = self
            .events
            .iter()
            .enumerate()
            .skip(position)
            .filter(|(_, event)| (first..end).contains(&event.ledger) && event.contract == contract)
            .take(limit)
            .collect();
        let cursor = match matching.last() {
            Some((index, event)) if matching.len() == limit => cursor(event.ledger, index + 1),
            _ => cursor(end - 1, u32::MAX as usize),
        };
        let events: Vec<_> = matching
            .iter()
            .map(|(index, event)| {
                json!({
                    "type": "contract", "ledger": event.ledger, "contractId": event.contract,
                    "id": format!("{index}"), "txHash": event.transaction,
                    "topic": event.topics.iter().map(encode).collect::<Vec<_>>(),
                    "value": encode(&self.altered_value(*index, &event.value)),
                })
            })
            .collect();
        Ok(json!({ "events": events, "latestLedger": self.sequence, "oldestLedger": self.oldest, "cursor": cursor }))
    }

    fn altered_value(&self, index: usize, value: &ScVal) -> ScVal {
        let (ScVal::Map(Some(map)), true) = (value, self.altered_event == Some(index)) else {
            return value.clone();
        };
        let fields = map.iter().cloned().map(|mut field| {
            if let ScVal::U64(amount) = &mut field.val {
                *amount += 1;
            }
            field
        });
        let fields: Vec<_> = fields.collect();
        ScVal::Map(Some(services::xdr::ScMap(fields.try_into().expect("same size"))))
    }

    fn altered_authorization(&self, honest: &[SorobanAuthorizationEntry], call: &HostFunction) -> Vec<String> {
        let mut entries = honest.to_vec();
        let first = entries.first().cloned();
        let root = entries.first_mut().map(|entry| &mut entry.root_invocation.function);
        match (self.authorization, root) {
            (Authorization::Missing, _) => entries.clear(),
            (Authorization::Repeated, _) => entries.extend(first),
            (Authorization::OtherArgument, Some(SorobanAuthorizedFunction::ContractFn(root))) => {
                root.args = vec![ScVal::Bytes(vec![7; 32].try_into().expect("short"))]
                    .try_into()
                    .expect("short");
            }
            (Authorization::WholeCall, Some(SorobanAuthorizedFunction::ContractFn(root))) => {
                if let HostFunction::InvokeContract(call) = call {
                    root.args = call.args.clone();
                }
            }
            _ => {}
        }
        entries.iter().map(encode).collect()
    }

    fn decode_transaction(params: &Value) -> Result<(TransactionEnvelope, Transaction), (i64, String)> {
        let text = params["transaction"].as_str().unwrap_or_default();
        let envelope = TransactionEnvelope::from_xdr_base64(text, xdr_limits())
            .map_err(|_| (-32602, "cannot decode the transaction".to_owned()))?;
        match &envelope {
            TransactionEnvelope::Tx(inner) => {
                let transaction = inner.tx.clone();
                Ok((envelope, transaction))
            }
            _ => Err((-32602, "unsupported envelope".to_owned())),
        }
    }

    fn simulate(&mut self, params: &Value) -> Result<Value, (i64, String)> {
        let (_, transaction) = Self::decode_transaction(params)?;
        let [operation] = transaction.operations.as_slice() else {
            return Err((-32602, "one operation expected".into()));
        };
        let OperationBody::InvokeHostFunction(invocation) = &operation.body else {
            return Err((-32602, "contract call expected".into()));
        };
        self.statistics.simulations += 1;
        let source = account_id(operation.source_account.as_ref().unwrap_or(&transaction.source_account));
        let outcome = simulate_invoke_host_function_op(
            Rc::new(Snapshot(Rc::clone(&self.entries))),
            &self.settings,
            &SimulationAdjustmentConfig::default_adjustment(),
            &self.info(self.sequence),
            invocation.host_function.clone(),
            RecordingInvocationAuthMode::recording(true, false),
            &source,
            [0; 32],
            false,
        )
        .map_err(|error| (-32603, error.to_string()))?;
        let value = match outcome.invoke_result {
            Ok(value) => value,
            Err(error) => return Ok(json!({ "error": format!("{error:?}"), "latestLedger": self.sequence })),
        };
        let data = outcome.transaction_data.ok_or((-32603, "no resources".to_owned()))?;
        let authorizations = self.altered_authorization(&outcome.auth, &invocation.host_function);
        Ok(json!({
            "transactionData": encode(&data), "minResourceFee": data.resource_fee.to_string(),
            "results": [{ "auth": authorizations, "xdr": encode(&value) }],
            "latestLedger": self.sequence,
        }))
    }

    fn send(&mut self, params: &Value) -> Result<Value, (i64, String)> {
        let (envelope, transaction) = Self::decode_transaction(params)?;
        let hash = envelope.hash(network()).expect("envelope hashes");
        let text = api::encoding::encode_hex(&hash);
        let status = |status: &str, detail: Option<TransactionResultResult>| {
            json!({
                "hash": text, "status": status, "latestLedger": self.sequence,
                "latestLedgerCloseTime": now().to_string(),
                "errorResultXdr": detail.map(|detail| result(0, detail)),
            })
        };
        if self.queue.iter().any(|queued| queued.hash == text) {
            return Ok(status("DUPLICATE", None));
        }
        let source = account_id(&transaction.source_account);
        if self.busy_replies > 0 || self.queue.iter().any(|queued| queued.source == source) {
            self.busy_replies = self.busy_replies.saturating_sub(1);
            let reply = status("TRY_AGAIN_LATER", None);
            self.statistics.busy += 1;
            return Ok(reply);
        }
        let refusal = self.validate(&envelope, &transaction, &source, &hash);
        if let Some(refusal) = refusal {
            return Ok(status("ERROR", Some(refusal)));
        }
        let reply = status("PENDING", None);
        self.statistics.sent += 1;
        self.queue.push_back(Queued {
            hash: text,
            source,
            transaction,
        });
        if self.lost_replies > 0 {
            self.lost_replies -= 1;
            return Err((-32603, "lost".into()));
        }
        Ok(reply)
    }

    fn validate(
        &self,
        envelope: &TransactionEnvelope,
        transaction: &Transaction,
        source: &AccountId,
        hash: &[u8; 32],
    ) -> Option<TransactionResultResult> {
        let TransactionEnvelope::Tx(inner) = envelope else {
            return Some(TransactionResultResult::TxNotSupported);
        };
        if bytes(envelope).len() > MAXIMUM_TRANSACTION_BYTES {
            return Some(TransactionResultResult::TxSorobanInvalid);
        }
        let Some(account) = self.account(source) else {
            return Some(TransactionResultResult::TxNoAccount);
        };
        if transaction.seq_num.0 != account.seq_num.0 + 1 {
            return Some(TransactionResultResult::TxBadSeq);
        }
        if account.balance < i64::from(transaction.fee) {
            return Some(TransactionResultResult::TxInsufficientBalance);
        }
        let mut signers = vec![source.clone()];
        signers.extend(
            transaction
                .operations
                .iter()
                .filter_map(|operation| operation.source_account.as_ref())
                .map(account_id),
        );
        signers.dedup();
        let is_signed = signers.iter().all(|AccountId(PublicKey::PublicKeyTypeEd25519(key))| {
            let key = ed25519_dalek::VerifyingKey::from_bytes(&key.0).expect("account key");
            inner.signatures.iter().any(|signature| {
                ed25519_dalek::Signature::from_slice(signature.signature.as_slice())
                    .is_ok_and(|signature| key.verify_strict(hash, &signature).is_ok())
            })
        });
        if !is_signed || inner.signatures.len() != signers.len() {
            return Some(TransactionResultResult::TxBadAuth);
        }
        self.is_late(transaction, self.sequence + 1)
            .then_some(TransactionResultResult::TxTooLate)
    }

    fn is_late(&self, transaction: &Transaction, ledger: u32) -> bool {
        let (time, bounds) = match &transaction.cond {
            Preconditions::None => (None, None),
            Preconditions::Time(time) => (Some(time), None),
            Preconditions::V2(conditions) => (conditions.time_bounds.as_ref(), conditions.ledger_bounds.as_ref()),
        };
        let is_past_time = time.is_some_and(|time| time.max_time.0 < self.now());
        is_past_time || bounds.is_some_and(|bounds| bounds.max_ledger <= ledger)
    }

    fn get_transaction(&self, params: &Value) -> Result<Value, (i64, String)> {
        let hash = params["hash"].as_str().unwrap_or_default();
        let found = self.applied.get(hash).filter(|applied| applied.ledger <= self.sequence);
        Ok(json!({
            "status": found.map_or("NOT_FOUND", |applied| if applied.is_success { "SUCCESS" } else { "FAILED" }),
            "ledger": found.map_or(0, |applied| applied.ledger),
            "resultXdr": found.map(|applied| applied.result.clone()),
            "latestLedger": self.sequence, "latestLedgerCloseTime": self.close_time(self.sequence),
            "oldestLedger": self.oldest, "oldestLedgerCloseTime": self.close_time(self.oldest),
        }))
    }

    pub fn close(&mut self) {
        if self.is_recording {
            self.views.push(View {
                entries: Rc::clone(&self.entries),
                sequence: self.sequence,
                events: self.events.len(),
            });
        }
        self.sequence += 1;
        let mut instructions = 0u64;
        while let Some(queued) = self.queue.pop_front() {
            let declared = match &queued.transaction.ext {
                TransactionExt::V1(data) => u64::from(data.resources.instructions),
                TransactionExt::V0 => 0,
            };
            if instructions + declared > LEDGER_INSTRUCTIONS {
                self.queue.push_front(queued);
                return;
            }
            instructions += declared;
            let is_next = self
                .account(&queued.source)
                .is_some_and(|account| account.seq_num.0 + 1 == queued.transaction.seq_num.0);
            if is_next && !self.is_late(&queued.transaction, self.sequence) {
                self.apply(&queued);
            }
        }
    }

    fn apply(&mut self, queued: &Queued) {
        let mut account = self.account(&queued.source).expect("validated source exists");
        account.seq_num = queued.transaction.seq_num.clone();
        account.balance -= i64::from(queued.transaction.fee);
        self.put(LedgerEntryData::Account(account), None);
        let before = Rc::clone(&self.entries);
        let events = self.events.len();
        let outcome = self.execute(queued);
        let (is_success, detail) = match outcome {
            Ok(()) => (true, TransactionResultResult::TxSuccess(Default::default())),
            Err(Rejection { outcome, reason }) => {
                self.failures.push(reason);
                self.entries = before;
                self.events.truncate(events);
                let operation = OperationResult::OpInner(OperationResultTr::InvokeHostFunction(outcome));
                let operations = vec![operation].try_into().expect("one result");
                (false, TransactionResultResult::TxFailed(operations))
            }
        };
        if is_success {
            self.statistics.succeeded += 1;
        } else {
            self.statistics.failed += 1;
        }
        self.closed.push(Closed {
            hash: queued.hash.clone(),
            is_success,
            transaction: queued.transaction.clone(),
            bytes: bytes(&queued.transaction).len(),
        });
        self.applied.insert(
            queued.hash.clone(),
            Applied {
                ledger: self.sequence,
                is_success,
                result: result(i64::from(queued.transaction.fee), detail),
            },
        );
    }

    fn execute(&mut self, queued: &Queued) -> Result<(), Rejection> {
        for operation in queued.transaction.operations.iter() {
            let source = operation
                .source_account
                .as_ref()
                .map_or(queued.source.clone(), account_id);
            match &operation.body {
                OperationBody::CreateAccount(create) => {
                    self.move_native(&source, -create.starting_balance)?;
                    self.create_account(&create.destination, create.starting_balance);
                }
                OperationBody::Payment(payment) => {
                    self.move_native(&source, -payment.amount)?;
                    self.move_native(&account_id(&payment.destination), payment.amount)?;
                }
                OperationBody::ChangeTrust(change) => self.trust(&source, &change.line)?,
                OperationBody::InvokeHostFunction(invocation) => {
                    let TransactionExt::V1(data) = &queued.transaction.ext else {
                        return Err("no resources".into());
                    };
                    self.enforce(&source, invocation, data, queued)?;
                }
                _ => return Err("unsupported operation".into()),
            }
        }
        Ok(())
    }

    fn move_native(&mut self, id: &AccountId, change: i64) -> Result<(), String> {
        let mut account = self.account(id).ok_or("missing account")?;
        account.balance = account
            .balance
            .checked_add(change)
            .filter(|balance| *balance >= 0)
            .ok_or("underfunded")?;
        self.put(LedgerEntryData::Account(account), None);
        Ok(())
    }

    pub fn trust(&mut self, id: &AccountId, line: &ChangeTrustAsset) -> Result<(), String> {
        let asset = match line {
            ChangeTrustAsset::CreditAlphanum4(asset) => TrustLineAsset::CreditAlphanum4(asset.clone()),
            ChangeTrustAsset::CreditAlphanum12(asset) => TrustLineAsset::CreditAlphanum12(asset.clone()),
            _ => return Err("unsupported asset".into()),
        };
        const AUTHORIZED: u32 = 1;
        self.put(
            LedgerEntryData::Trustline(TrustLineEntry {
                account_id: id.clone(),
                asset,
                balance: 0,
                limit: i64::MAX,
                flags: AUTHORIZED,
                ext: TrustLineEntryExt::V0,
            }),
            None,
        );
        Ok(())
    }

    fn enforce(
        &mut self,
        source: &AccountId,
        invocation: &InvokeHostFunctionOp,
        data: &SorobanTransactionData,
        queued: &Queued,
    ) -> Result<(), Rejection> {
        let budget = Budget::try_from_configs(
            u64::from(data.resources.instructions),
            u64::from(self.settings.tx_memory_limit),
            self.settings.cpu_cost_params.clone(),
            self.settings.memory_cost_params.clone(),
        )?;
        let footprint = &data.resources.footprint;
        let keys = footprint.read_only.iter().chain(footprint.read_write.iter());
        let mut loaded = Vec::new();
        for key in keys {
            if let Some((entry, _)) = self.entries.get(key)
                && let LedgerEntryData::ContractCode(contract) = &entry.data
                && !self.modules.contains_module(&contract.hash)?
            {
                self.modules.parse_and_cache_module_simple(
                    &compiler(&self.settings),
                    PROTOCOL,
                    contract.code.as_slice(),
                )?;
            }
            loaded.push(match self.entries.get(key) {
                Some((entry, live_until)) => {
                    let encoded = bytes(entry.as_ref());
                    let size = entry_size_for_rent(&Budget::default(), entry, encoded.len() as u32)?;
                    let lifetime = live_until.map(|live_until_ledger| TtlLedgerEntryMeta {
                        live_until_ledger,
                        entry_size_for_rent: size,
                    });
                    (Some(encoded), lifetime)
                }
                None => (None, None),
            });
        }
        let outcome = invoke_host_function(
            &budget,
            false,
            bytes(&invocation.host_function),
            bytes(&data.resources),
            &[],
            bytes(source),
            invocation.auth.iter().map(bytes).collect::<Vec<_>>().into_iter(),
            self.info(self.sequence),
            loaded.into_iter(),
            vec![0; 32],
            &mut Vec::new(),
            None,
            Some(self.modules.clone()),
        )?;
        let value = outcome.encoded_invoke_result?;
        let written: usize = outcome
            .ledger_changes
            .iter()
            .filter(|change| !change.read_only)
            .filter_map(|change| change.encoded_new_value.as_ref())
            .map(Vec::len)
            .sum();
        if written > data.resources.write_bytes as usize {
            return Err(Rejection {
                outcome: InvokeHostFunctionResult::ResourceLimitExceeded,
                reason: format!("wrote {written} of {} bytes", data.resources.write_bytes),
            });
        }
        let event_bytes: usize = outcome.encoded_contract_events.iter().map(Vec::len).sum::<usize>() + value.len();
        let resources = TransactionResources {
            instructions: data.resources.instructions,
            disk_read_entries: 0,
            write_entries: footprint.read_write.len() as u32,
            disk_read_bytes: data.resources.disk_read_bytes,
            write_bytes: data.resources.write_bytes,
            contract_events_size_bytes: event_bytes as u32,
            transaction_size_bytes: bytes(&queued.transaction).len() as u32,
        };
        let (fixed, refundable) = compute_transaction_resource_fee(&resources, &self.settings.fee_configuration);
        let rent = compute_rent_fee(
            &extract_rent_changes(&outcome.ledger_changes),
            &self.settings.rent_fee_configuration,
            self.sequence,
        );
        if fixed + refundable + rent > data.resource_fee {
            return Err(Rejection {
                outcome: InvokeHostFunctionResult::InsufficientRefundableFee,
                reason: format!(
                    "resource fee {} is below {fixed} + {refundable} + {rent}",
                    data.resource_fee
                ),
            });
        }
        for change in outcome.ledger_changes {
            let key = LedgerKey::from_xdr(&change.encoded_key, xdr_limits()).map_err(|error| error.to_string())?;
            let live_until = change.ttl_change.map(|change| change.new_live_until_ledger);
            let entries = Rc::make_mut(&mut self.entries);
            match (change.read_only, change.encoded_new_value) {
                (false, Some(encoded)) => {
                    let entry = LedgerEntry::from_xdr(&encoded, xdr_limits()).map_err(|error| error.to_string())?;
                    entries.insert(key, (Rc::new(entry), live_until));
                }
                (false, None) => {
                    entries.remove(&key);
                }
                (true, _) => {
                    if let Some(entry) = entries.get_mut(&key) {
                        entry.1 = live_until.or(entry.1);
                    }
                }
            }
        }
        let events = outcome
            .encoded_contract_events
            .iter()
            .map(|event| ContractEvent::from_xdr(event, xdr_limits()).map_err(|error| error.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        self.record(&events, &queued.hash);
        Ok(())
    }
}
