use std::fmt;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail, ensure};
use api::encoding::encode_hex;
use client::history::printable;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use stellar_xdr::{
    AccountId, DecoratedSignature, Hash, HostFunction, Int128Parts, InvokeContractArgs, InvokeHostFunctionOp,
    LedgerEntryData, LedgerKey, LedgerKeyAccount, Limits, Memo, MuxedAccount, Operation, OperationBody, Preconditions,
    PublicKey, ReadXdr, ScAddress, ScBytes, ScSymbol, ScVal, SequenceNumber, Signature, SignatureHint,
    SorobanAuthorizationEntry, SorobanAuthorizedFunction, SorobanAuthorizedInvocation, SorobanCredentials,
    SorobanTransactionData, TimeBounds, TimePoint, Transaction, TransactionEnvelope, TransactionExt, TransactionResult,
    TransactionSignaturePayload, TransactionSignaturePayloadTaggedTransaction, TransactionV1Envelope, Uint256, VecM,
    WriteXdr,
};

use crate::http::Http;

const INCLUSION_FEE: u64 = 100_000;
const MAXIMUM_FEE: u64 = 100_000_000;
const VALIDITY_SECONDS: u64 = 300;
const POLL: Duration = Duration::from_secs(1);
const POLLS: u32 = 330;
const XDR_LIMIT: usize = 8 * 1024 * 1024;
const XDR_DEPTH: u32 = 200;

pub struct Rpc {
    http: Http,
    network: [u8; 32],
}

pub enum Approval<'a> {
    Spend([u8; 32]),
    Deposit { token: &'a str, amount: u64 },
}

pub struct Simulated {
    pub value: ScVal,
    pub ledger: u32,
    raw: Value,
    transaction: Transaction,
}

pub struct Receipt {
    pub hash: [u8; 32],
    pub ledger: u32,
    pub fee_stroops: Option<i64>,
    pub instructions: Option<u32>,
    pub bytes: Option<usize>,
    pub wait: Duration,
}

#[derive(Debug)]
pub enum CallFailed {
    Simulation {
        function: String,
        codes: Vec<u32>,
        reason: String,
    },
    OnChain {
        hash: [u8; 32],
    },
}

impl fmt::Display for CallFailed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Simulation { function, reason, .. } => write!(formatter, "{function} would fail: {reason}"),
            Self::OnChain { hash } => write!(formatter, "transaction {} failed on chain", encode_hex(hash)),
        }
    }
}

impl std::error::Error for CallFailed {}

pub fn limits() -> Limits {
    Limits {
        depth: XDR_DEPTH,
        len: XDR_LIMIT,
    }
}

pub fn number(value: &Value, name: &str) -> Result<u32> {
    let field = value[name]
        .as_u64()
        .with_context(|| format!("RPC answer lacks {name}"))?;
    Ok(u32::try_from(field)?)
}

pub fn text<'a>(value: &'a Value, name: &str) -> Result<&'a str> {
    value[name].as_str().with_context(|| format!("RPC answer lacks {name}"))
}

fn simulation_failure(function: &str, message: &str) -> CallFailed {
    const PREFIX: &str = "Error(Contract, #";
    let mut codes: Vec<u32> = message
        .match_indices(PREFIX)
        .filter_map(|(start, _)| message[start + PREFIX.len()..].split(')').next()?.parse().ok())
        .collect();
    codes.dedup();
    CallFailed::Simulation {
        function: function.to_owned(),
        codes,
        reason: printable(message.lines().next().unwrap_or("no reason given")),
    }
}

impl Rpc {
    pub fn new(url: &str, network: [u8; 32]) -> Result<Self> {
        Ok(Self {
            http: Http::new(url)?,
            network,
        })
    }

    pub fn call(&self, method: &str, parameters: &Value) -> Result<Value> {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": parameters});
        let mut answer: Value = self.http.post("", &request)?;
        if let Some(error) = answer.get("error") {
            bail!(
                "{method} failed: {}",
                printable(error["message"].as_str().unwrap_or("unknown error"))
            );
        }
        Ok(answer["result"].take())
    }

    fn sequence(&self, account: &[u8; 32]) -> Result<i64> {
        let key = LedgerKey::Account(LedgerKeyAccount {
            account_id: AccountId(PublicKey::PublicKeyTypeEd25519(Uint256(*account))),
        });
        let answer = self.call("getLedgerEntries", &json!({"keys": [key.to_xdr_base64(limits())?]}))?;
        let entry = answer["entries"][0]["xdr"]
            .as_str()
            .context("the Stellar account does not exist, fund it first")?;
        match LedgerEntryData::from_xdr_base64(entry, limits())? {
            LedgerEntryData::Account(entry) => Ok(entry.seq_num.0),
            _ => bail!("RPC answered with another ledger entry"),
        }
    }

    pub fn view(&self, contract: &str, function: &str) -> Result<(ScVal, u32)> {
        let simulated = self.simulate_from([0; 32], 1, contract, function, Vec::new())?;
        Ok((simulated.value, simulated.ledger))
    }

    pub fn simulate(
        &self,
        account: &[u8; 32],
        contract: &str,
        function: &str,
        arguments: Vec<ScVal>,
    ) -> Result<Simulated> {
        let sequence = self.sequence(account)?.checked_add(1).context("account sequence")?;
        self.simulate_from(*account, sequence, contract, function, arguments)
    }

    fn simulate_from(
        &self,
        account: [u8; 32],
        sequence: i64,
        contract: &str,
        function: &str,
        arguments: Vec<ScVal>,
    ) -> Result<Simulated> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let operation = InvokeHostFunctionOp {
            host_function: HostFunction::InvokeContract(InvokeContractArgs {
                contract_address: contract.parse().map_err(|_| anyhow!("contract address"))?,
                function_name: ScSymbol::try_from(function).map_err(|_| anyhow!("function name"))?,
                args: arguments.try_into()?,
            }),
            auth: VecM::default(),
        };
        let transaction = Transaction {
            source_account: MuxedAccount::Ed25519(Uint256(account)),
            fee: 0,
            seq_num: SequenceNumber(sequence),
            cond: Preconditions::Time(TimeBounds {
                min_time: TimePoint(0),
                max_time: TimePoint(now + VALIDITY_SECONDS),
            }),
            memo: Memo::None,
            operations: vec![Operation {
                source_account: None,
                body: OperationBody::InvokeHostFunction(operation),
            }]
            .try_into()?,
            ext: TransactionExt::V0,
        };
        let envelope = envelope(transaction.clone(), VecM::default()).to_xdr_base64(limits())?;
        let raw = self.call("simulateTransaction", &json!({"transaction": envelope}))?;
        if let Some(error) = raw["error"].as_str() {
            return Err(simulation_failure(function, error).into());
        }
        Ok(Simulated {
            ledger: number(&raw, "latestLedger")?,
            value: ScVal::from_xdr_base64(text(&raw["results"][0], "xdr")?, limits())?,
            raw,
            transaction,
        })
    }

    pub fn submit(&self, key: &SigningKey, simulated: Simulated, approval: &Approval) -> Result<Receipt> {
        let Simulated {
            raw, mut transaction, ..
        } = simulated;
        ensure!(
            raw.get("restorePreamble").is_none_or(Value::is_null),
            "an archived entry must be restored first"
        );
        let data = SorobanTransactionData::from_xdr_base64(text(&raw, "transactionData")?, limits())?;
        let resource_fee: u64 = text(&raw, "minResourceFee")?.parse()?;
        let fee = resource_fee.checked_add(INCLUSION_FEE).context("fee")?;
        ensure!(fee <= MAXIMUM_FEE, "RPC asks for a network fee of {fee} stroops");
        transaction.fee = u32::try_from(fee)?;
        let mut operations = transaction.operations.to_vec();
        let [operation] = operations.as_mut_slice() else {
            bail!("expected one operation");
        };
        let OperationBody::InvokeHostFunction(invocation) = &mut operation.body else {
            bail!("expected a contract call");
        };
        invocation.auth = authorizations(&raw, &invocation.host_function, approval)?;
        transaction.operations = operations.try_into()?;
        let instructions = data.resources.instructions;
        transaction.ext = TransactionExt::V1(data);
        let payload = TransactionSignaturePayload {
            network_id: Hash(self.network),
            tagged_transaction: TransactionSignaturePayloadTaggedTransaction::Tx(transaction.clone()),
        };
        let hash: [u8; 32] = Sha256::digest(payload.to_xdr(limits())?).into();
        let public = key.verifying_key().to_bytes();
        let signature = DecoratedSignature {
            hint: SignatureHint([public[28], public[29], public[30], public[31]]),
            signature: Signature(key.sign(&hash).to_bytes().to_vec().try_into()?),
        };
        let signed = envelope(transaction, vec![signature].try_into()?);
        let bytes = signed.to_xdr(limits())?.len();
        let sent = self.call(
            "sendTransaction",
            &json!({"transaction": signed.to_xdr_base64(limits())?}),
        )?;
        let status = text(&sent, "status")?;
        ensure!(
            status == "PENDING" || status == "DUPLICATE",
            "the network refused the transaction: {}",
            printable(status)
        );
        let mut receipt = self.wait(hash)?;
        receipt.instructions = Some(instructions);
        receipt.bytes = Some(bytes);
        Ok(receipt)
    }

    pub fn wait(&self, hash: [u8; 32]) -> Result<Receipt> {
        let start = Instant::now();
        let request = json!({"hash": encode_hex(&hash)});
        for _ in 0..POLLS {
            let Ok(answer) = self.call("getTransaction", &request) else {
                sleep(POLL);
                continue;
            };
            match text(&answer, "status")? {
                "NOT_FOUND" => sleep(POLL),
                "SUCCESS" => {
                    let result = TransactionResult::from_xdr_base64(text(&answer, "resultXdr")?, limits());
                    return Ok(Receipt {
                        hash,
                        ledger: number(&answer, "ledger")?,
                        fee_stroops: result.ok().map(|result| result.fee_charged),
                        instructions: None,
                        bytes: None,
                        wait: start.elapsed(),
                    });
                }
                _ => return Err(CallFailed::OnChain { hash }.into()),
            }
        }
        bail!("transaction {} is not final yet, sync later", encode_hex(&hash))
    }
}

fn envelope(transaction: Transaction, signatures: VecM<DecoratedSignature, 20>) -> TransactionEnvelope {
    TransactionEnvelope::Tx(TransactionV1Envelope {
        tx: transaction,
        signatures,
    })
}

fn permitted(expected: &InvokeContractArgs, approval: &Approval) -> Result<SorobanAuthorizedInvocation> {
    let mut root = expected.clone();
    let mut nested = Vec::new();
    match approval {
        Approval::Spend(digest) => {
            root.args = vec![ScVal::Bytes(ScBytes(digest.to_vec().try_into()?))].try_into()?;
        }
        Approval::Deposit { token, amount } => {
            let from = root.args.first().context("the deposit names no account")?.clone();
            let payment = InvokeContractArgs {
                contract_address: token.parse::<ScAddress>().map_err(|_| anyhow!("token address"))?,
                function_name: ScSymbol::try_from("transfer").map_err(|_| anyhow!("function name"))?,
                args: vec![
                    from,
                    ScVal::Address(root.contract_address.clone()),
                    ScVal::I128(Int128Parts { hi: 0, lo: *amount }),
                ]
                .try_into()?,
            };
            nested.push(SorobanAuthorizedInvocation {
                function: SorobanAuthorizedFunction::ContractFn(payment),
                sub_invocations: VecM::default(),
            });
        }
    }
    Ok(SorobanAuthorizedInvocation {
        function: SorobanAuthorizedFunction::ContractFn(root),
        sub_invocations: nested.try_into()?,
    })
}

fn authorizations(
    raw: &Value,
    function: &HostFunction,
    approval: &Approval,
) -> Result<VecM<SorobanAuthorizationEntry>> {
    let HostFunction::InvokeContract(expected) = function else {
        bail!("expected a contract call");
    };
    let expected = permitted(expected, approval)?;
    let mut entries = Vec::new();
    for entry in raw["results"][0]["auth"].as_array().into_iter().flatten() {
        let entry = SorobanAuthorizationEntry::from_xdr_base64(entry.as_str().context("authorization")?, limits())?;
        ensure!(
            matches!(entry.credentials, SorobanCredentials::SourceAccount),
            "the call needs a signature from another account"
        );
        ensure!(
            entry.root_invocation == expected,
            "RPC asks to authorize something other than this call"
        );
        entries.push(entry);
    }
    ensure!(
        entries.len() == 1,
        "RPC asks for {} authorizations instead of one",
        entries.len()
    );
    Ok(entries.try_into()?)
}
