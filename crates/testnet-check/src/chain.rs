use std::io::Write;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use stellar_xdr::{
    AccountId, ContractEventBody, DiagnosticEvent, HostFunction, InvokeContractArgs, InvokeHostFunctionOp,
    LedgerEntryData, LedgerKey, LedgerKeyAccount, Limits, Memo, MuxedAccount, Operation, OperationBody, Preconditions,
    PublicKey, ReadXdr, ScAddress, ScSymbol, ScVal, SequenceNumber, SorobanAuthorizationEntry, SorobanTransactionData,
    SorobanTransactionMetaExt, Transaction, TransactionEnvelope, TransactionExt, TransactionMeta, TransactionResult,
    TransactionV1Envelope, VecM, WriteXdr,
};

const INCLUSION_FEE: u64 = 10_000;
const POLLS: usize = 40;
const RETRIES: usize = 5;
const TIMEOUT: Duration = Duration::from_secs(30);
const PAUSE: Duration = Duration::from_secs(2);

pub struct Chain {
    agent: ureq::Agent,
    url: String,
}

pub struct Account {
    pub identity: String,
    pub address: String,
}

pub struct Call<'a> {
    pub contract: &'a str,
    pub function: &'static str,
    pub arguments: Vec<ScVal>,
}

pub struct Prepared {
    transaction: Transaction,
    pub value: ScVal,
}

pub struct Receipt {
    pub hash: String,
    pub is_successful: bool,
    pub measured: Value,
}

fn contract_code(text: &str) -> Option<u32> {
    let start = text.find("Error(Contract, #")? + "Error(Contract, #".len();
    text[start..].split(')').next()?.parse().ok()
}

fn run_cli(arguments: &[&str], input: Option<&str>) -> Result<String> {
    let mut child = Command::new("stellar")
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .context("stdin")?
        .write_all(input.unwrap_or_default().as_bytes())?;
    let output = child.wait_with_output()?;
    ensure!(
        output.status.success(),
        "stellar {}: {}",
        arguments[0],
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

impl Account {
    pub fn load(identity: &str) -> Result<Self> {
        Ok(Self {
            identity: identity.to_owned(),
            address: run_cli(&["keys", "address", identity], None)?,
        })
    }
}

impl Prepared {
    pub fn replace_arguments(&mut self, arguments: Vec<ScVal>, approval: ScVal) -> Result<()> {
        let mut operations = self.transaction.operations.to_vec();
        let OperationBody::InvokeHostFunction(operation) = &mut operations[0].body else {
            bail!("not a contract call");
        };
        let HostFunction::InvokeContract(call) = &mut operation.host_function else {
            bail!("not a contract call");
        };
        call.args = arguments.try_into()?;
        let approved: VecM<ScVal> = vec![approval].try_into()?;
        operation.auth = operation
            .auth
            .iter()
            .cloned()
            .map(|mut entry| {
                if let stellar_xdr::SorobanAuthorizedFunction::ContractFn(root) = &mut entry.root_invocation.function {
                    root.args = approved.clone();
                }
                entry
            })
            .collect::<Vec<_>>()
            .try_into()?;
        self.transaction.operations = operations.try_into()?;
        Ok(())
    }
}

fn metrics(events: &Value) -> Value {
    let mut found = serde_json::Map::new();
    for text in events.as_array().into_iter().flatten().filter_map(Value::as_str) {
        let Ok(event) = DiagnosticEvent::from_xdr_base64(text, Limits::none()) else {
            continue;
        };
        let ContractEventBody::V0(body) = event.event.body;
        if let ([ScVal::Symbol(kind), ScVal::Symbol(name)], ScVal::U64(value)) = (body.topics.as_slice(), &body.data)
            && kind.0.to_utf8_string_lossy() == "core_metrics"
        {
            found.insert(name.0.to_utf8_string_lossy(), json!(value));
        }
    }
    Value::Object(found)
}

fn fees(meta: &str) -> Result<Value> {
    let ext = match TransactionMeta::from_xdr_base64(meta, Limits::none())? {
        TransactionMeta::V3(meta) => meta.soroban_meta.map(|meta| meta.ext),
        TransactionMeta::V4(meta) => meta.soroban_meta.map(|meta| meta.ext),
        _ => None,
    };
    let Some(SorobanTransactionMetaExt::V1(fees)) = ext else {
        return Ok(Value::Null);
    };
    Ok(json!({
        "non_refundable": fees.total_non_refundable_resource_fee_charged,
        "refundable_with_rent": fees.total_refundable_resource_fee_charged,
        "rent": fees.rent_fee_charged,
    }))
}

impl Chain {
    pub fn new(url: &str) -> Self {
        Self {
            agent: ureq::Agent::config_builder()
                .timeout_global(Some(TIMEOUT))
                .build()
                .into(),
            url: url.to_owned(),
        }
    }

    pub fn rpc(&self, method: &str, parameters: Value) -> Result<Value> {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": parameters});
        for _ in 0..RETRIES {
            let Ok(mut response) = self.agent.post(&self.url).send_json(&body) else {
                sleep(PAUSE);
                continue;
            };
            let mut value: Value = response.body_mut().with_config().limit(64 << 20).read_json()?;
            if let Some(error) = value.get("error") {
                bail!("{method}: {error}");
            }
            return Ok(value["result"].take());
        }
        bail!("{method}: no answer")
    }

    pub fn ledger(&self) -> Result<u32> {
        let sequence = self.rpc("getLatestLedger", json!({}))?["sequence"].as_u64();
        Ok(u32::try_from(sequence.context("ledger sequence")?)?)
    }

    pub fn wait_past(&self, ledger: u32) -> Result<()> {
        for _ in 0..POLLS {
            if self.ledger()? > ledger {
                return Ok(());
            }
            sleep(PAUSE);
        }
        bail!("ledger {ledger} did not close")
    }

    fn sequence(&self, account: &AccountId) -> Result<i64> {
        let key = LedgerKey::Account(LedgerKeyAccount {
            account_id: account.clone(),
        });
        let found = self.rpc(
            "getLedgerEntries",
            json!({"keys": [key.to_xdr_base64(Limits::none())?]}),
        )?;
        let text = found["entries"][0]["xdr"].as_str().context("account exists")?;
        match LedgerEntryData::from_xdr_base64(text, Limits::none())? {
            LedgerEntryData::Account(entry) => Ok(entry.seq_num.0),
            _ => bail!("not an account"),
        }
    }

    pub fn simulate(&self, source: &Account, call: &Call) -> Result<Result<Prepared, u32>> {
        let account: AccountId = source.address.parse().map_err(|_| anyhow!("account address"))?;
        let AccountId(PublicKey::PublicKeyTypeEd25519(key)) = &account;
        let mut operation = InvokeHostFunctionOp {
            host_function: HostFunction::InvokeContract(InvokeContractArgs {
                contract_address: address(call.contract)?,
                function_name: ScSymbol::try_from(call.function).map_err(|_| anyhow!("function name"))?,
                args: call.arguments.clone().try_into()?,
            }),
            auth: VecM::default(),
        };
        let build = |operation: &InvokeHostFunctionOp, fee, ext| -> Result<Transaction> {
            Ok(Transaction {
                source_account: MuxedAccount::Ed25519(key.clone()),
                fee,
                seq_num: SequenceNumber(self.sequence(&account)? + 1),
                cond: Preconditions::None,
                memo: Memo::None,
                operations: vec![Operation {
                    source_account: None,
                    body: OperationBody::InvokeHostFunction(operation.clone()),
                }]
                .try_into()?,
                ext,
            })
        };
        let draft = unsigned(build(&operation, 0, TransactionExt::V0)?).to_xdr_base64(Limits::none())?;
        let simulated = self.rpc("simulateTransaction", json!({"transaction": draft}))?;
        if let Some(error) = simulated["error"].as_str() {
            return match contract_code(error) {
                Some(code) => Ok(Err(code)),
                None => bail!("simulation of {}: {error}", call.function),
            };
        }
        let result = &simulated["results"][0];
        let value = ScVal::from_xdr_base64(result["xdr"].as_str().context("result")?, Limits::none())?;
        let auth: Vec<SorobanAuthorizationEntry> = result["auth"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|entry| SorobanAuthorizationEntry::from_xdr_base64(entry, Limits::none()))
            .collect::<Result<_, _>>()?;
        operation.auth = auth.try_into()?;
        let data = simulated["transactionData"].as_str().context("transaction data")?;
        let data = SorobanTransactionData::from_xdr_base64(data, Limits::none())?;
        let resource_fee: u64 = simulated["minResourceFee"].as_str().context("resource fee")?.parse()?;
        let fee = u32::try_from(resource_fee + INCLUSION_FEE)?;
        let transaction = build(&operation, fee, TransactionExt::V1(data))?;
        Ok(Ok(Prepared { transaction, value }))
    }

    pub fn send(&self, source: &Account, prepared: &Prepared) -> Result<Receipt> {
        let draft = unsigned(prepared.transaction.clone()).to_xdr_base64(Limits::none())?;
        let sign = [
            "tx",
            "sign",
            "--quiet",
            "--network",
            "testnet",
            "--sign-with-key",
            &source.identity,
        ];
        let signed = run_cli(&sign, Some(&draft))?;
        let envelope = TransactionEnvelope::from_xdr_base64(&signed, Limits::none())?;
        let envelope_bytes = envelope.to_xdr(Limits::none())?.len();
        let sent = self.rpc("sendTransaction", json!({"transaction": signed}))?;
        ensure!(sent["status"] == "PENDING", "send: {sent}");
        let hash = sent["hash"].as_str().context("hash")?.to_owned();
        for _ in 0..POLLS {
            sleep(PAUSE);
            let found = self.rpc("getTransaction", json!({"hash": hash}))?;
            if found["status"] != "NOT_FOUND" {
                return receipt(hash, &found, prepared, envelope_bytes);
            }
        }
        bail!("{hash} is not final")
    }
}

fn receipt(hash: String, found: &Value, prepared: &Prepared, envelope_bytes: usize) -> Result<Receipt> {
    let TransactionExt::V1(data) = &prepared.transaction.ext else {
        bail!("transaction has no resources");
    };
    let result = found["resultXdr"].as_str().context("result")?;
    let result = TransactionResult::from_xdr_base64(result, Limits::none())?;
    let resources = &data.resources;
    let is_successful = found["status"] == "SUCCESS";
    let measured = json!({
        "hash": hash,
        "successful": is_successful,
        "ledger": found["ledger"],
        "envelope_bytes": envelope_bytes,
        "declared_instructions": resources.instructions,
        "write_bytes": resources.write_bytes,
        "disk_read_bytes": resources.disk_read_bytes,
        "read_only_entries": resources.footprint.read_only.len(),
        "read_write_entries": resources.footprint.read_write.len(),
        "fee_charged": result.fee_charged,
        "fees": fees(found["resultMetaXdr"].as_str().context("meta")?)?,
        "metrics": metrics(&found["diagnosticEventsXdr"]),
    });
    Ok(Receipt {
        hash,
        is_successful,
        measured,
    })
}

fn unsigned(transaction: Transaction) -> TransactionEnvelope {
    TransactionEnvelope::Tx(TransactionV1Envelope {
        tx: transaction,
        signatures: VecM::default(),
    })
}

pub fn address(text: &str) -> Result<ScAddress> {
    text.parse().map_err(|_| anyhow!("address {text}"))
}
