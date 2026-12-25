mod chain;
mod values;

use std::path::Path;

use anyhow::{Context, Result, anyhow, ensure};
use api::encoding::{Amount, Hex32, HexBytes};
use api::pool::{EventBody, PoolEvent, SpendCall};
use client::address::Address;
use client::context::{PoolContext, StellarAddress};
use client::history::memo_from_text;
use client::keys::{Keys, Seed, SpendKey};
use client::pending::Intent;
use client::request::{SwapOrder, Terms};
use client::wallet::{Batch, Wallet};
use client_prover::SpendProver;
use rand::TryRng;
use rand::rngs::SysRng;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use stellar_xdr::ScVal;

use crate::chain::{Account, Call, Chain};
use crate::values::{account, approval, arguments, bytes, event, function, list, wide};

const USER: &str = "tacita-user";
const RELAYER: &str = "tacita-relayer";
const ATTACKER: &str = "tacita-attacker";
const ADMIN: &str = "tacita-admin";
const XLM: u32 = 1;
const TOKEN: u32 = 2;
const DEPOSIT: u64 = 500_000_000;
const PAYMENT: u64 = 200_000_000;
const WITHDRAWAL: u64 = 100_000_000;
const SWAPPED: u64 = 150_000_000;
const SECOND_SWAP: u64 = 100_000_000;
const PRICE_MOVE: u64 = 100_000_000;
const FEE: u64 = 1_000_000;
const EXPIRY_LEDGERS: u32 = 120;
const ARTIFACTS: &str = "target/wasm32v1-none/contract";
const SLIPPAGE_DIVISOR: u64 = 10;
const FAR_DEADLINE: u64 = 4_000_000_000;
const EVENT_PAGE: usize = 200;
const EVENT_PAGES: usize = 1_000;
const ERROR_NULLIFIER_SPENT: u32 = 12;
const ERROR_PROOF_REJECTED: u32 = 15;
const ERROR_ADAPTER_NOT_ALLOWED: u32 = 23;
const ERROR_SAME_ASSET: u32 = 25;

#[derive(Deserialize)]
struct Asset {
    contract: String,
}

#[derive(Deserialize)]
struct Exchange {
    router: String,
}

#[derive(Deserialize)]
struct WasmHashes {
    pool: String,
    verifier: String,
    adapter: String,
}

#[derive(Deserialize)]
struct Deployment {
    wasm_hashes: WasmHashes,
    network_passphrase: String,
    rpc_url: String,
    pool: String,
    verifier: String,
    adapter: String,
    deployed_ledger: u32,
    soroswap: Exchange,
    assets: Vec<Asset>,
}

struct Person {
    spend: SpendKey,
    wallet: Wallet,
}

struct Session {
    chain: Chain,
    deployment: Deployment,
    context: PoolContext,
    records: Vec<Value>,
}

type Substitution = (&'static str, u32, fn(&Session, &mut SpendCall) -> Result<()>);

impl Session {
    fn person(&self) -> Result<Person> {
        let mut seed = [0u8; 32];
        SysRng.try_fill_bytes(&mut seed)?;
        let keys = Keys::derive(&Seed::new(seed), &self.context);
        Ok(Person {
            spend: keys.spend,
            wallet: Wallet::new(self.context, keys.viewing),
        })
    }

    fn view(&self, contract: &str, function: &'static str, arguments: Vec<ScVal>) -> Result<ScVal> {
        let reader = Account::load(ADMIN)?;
        let call = Call {
            contract,
            function,
            arguments,
        };
        let simulated = self.chain.simulate(&reader, &call)?;
        Ok(simulated.map_err(|code| anyhow!("{function}: error {code}"))?.value)
    }

    fn submit(&mut self, step: &str, source: &Account, call: &Call) -> Result<ScVal> {
        let prepared = self
            .chain
            .simulate(source, call)?
            .map_err(|code| anyhow!("{step}: error {code}"))?;
        let receipt = self.chain.send(source, &prepared)?;
        self.record(step, receipt.measured);
        ensure!(receipt.is_successful, "{step} failed: {}", receipt.hash);
        Ok(prepared.value)
    }

    fn record(&mut self, step: &str, measured: Value) {
        println!("{step}: {measured}");
        self.records.push(json!({"step": step, "measured": measured}));
    }

    fn pool_call(&self, call: &SpendCall) -> Result<Call<'_>> {
        Ok(Call {
            contract: &self.deployment.pool,
            function: function(call),
            arguments: arguments(call)?,
        })
    }

    fn spend(&mut self, step: &str, relayer: &Account, call: &SpendCall) -> Result<()> {
        let prepared = self
            .chain
            .simulate(relayer, &self.pool_call(call)?)?
            .map_err(|code| anyhow!("{step}: error {code}"))?;
        let receipt = self.chain.send(relayer, &prepared)?;
        let mut measured = receipt.measured;
        measured["proof_bytes"] = json!(call.spend().proof.0.len());
        self.record(step, measured);
        ensure!(receipt.is_successful, "{step} failed: {}", receipt.hash);
        Ok(())
    }

    fn refuse(&mut self, step: &str, source: &Account, call: &SpendCall, expected: u32) -> Result<()> {
        let code = self
            .chain
            .simulate(source, &self.pool_call(call)?)?
            .err()
            .with_context(|| format!("{step} was accepted"))?;
        ensure!(code == expected, "{step}: error {code}, expected {expected}");
        self.record(step, json!({"refused_in_simulation": code}));
        Ok(())
    }

    fn events(&self) -> Result<Vec<PoolEvent>> {
        let filters = json!([{"type": "contract", "contractIds": [self.deployment.pool]}]);
        let mut parameters = json!({
            "startLedger": self.deployment.deployed_ledger,
            "xdrFormat": "json",
            "filters": filters,
            "pagination": {"limit": EVENT_PAGE},
        });
        let mut events = Vec::new();
        for _ in 0..EVENT_PAGES {
            let page = self.chain.rpc("getEvents", parameters)?;
            for raw in page["events"].as_array().context("events")? {
                events.extend(event(raw)?);
            }
            let cursor = page["cursor"].as_str().context("cursor")?.to_owned();
            let reached = cursor.split('-').next().context("cursor")?.parse::<u64>()? >> 32;
            if reached >= page["latestLedger"].as_u64().context("latest ledger")? {
                break;
            }
            parameters = json!({
                "xdrFormat": "json",
                "filters": filters,
                "pagination": {"limit": EVENT_PAGE, "cursor": cursor},
            });
        }
        Ok(events)
    }

    fn sync(&self, person: &mut Person) -> Result<()> {
        let ScVal::Bytes(root) = self.view(&self.deployment.pool, "root", Vec::new())? else {
            return Err(anyhow!("root is not bytes"));
        };
        let ScVal::U32(next_index) = self.view(&self.deployment.pool, "next_index", Vec::new())? else {
            return Err(anyhow!("index is not a number"));
        };
        let start = person.wallet.next_index();
        let mut events = self.events()?;
        events.retain(|event| event.first_leaf >= start);
        let batch = Batch {
            events,
            next_index,
            root: Hex32(root.as_slice().try_into()?),
            ledger: self.chain.ledger()?,
        };
        person.wallet.apply(&batch).map_err(|error| anyhow!("{error}"))
    }

    fn sync_past(&self, person: &mut Person) -> Result<()> {
        self.chain.wait_past(self.chain.ledger()?)?;
        self.sync(person)
    }

    fn terms(&self, relayer: &Account, fee: u64) -> Result<Terms> {
        Ok(Terms {
            relayer: StellarAddress::parse(&relayer.address)?,
            fee,
            expiry_ledger: self.chain.ledger()? + EXPIRY_LEDGERS,
            intent: Intent::New,
        })
    }

    fn contract(&self, asset: u32) -> &str {
        &self.deployment.assets[asset as usize - 1].contract
    }

    fn quote(&self, amount: u64) -> Result<u64> {
        let path = list(vec![account(self.contract(XLM))?, account(self.contract(TOKEN))?])?;
        let amounts = self.view(
            &self.deployment.soroswap.router,
            "router_get_amounts_out",
            vec![wide(amount), path],
        )?;
        let ScVal::Vec(Some(amounts)) = amounts else {
            return Err(anyhow!("quote is not a list"));
        };
        match amounts.last() {
            Some(ScVal::I128(value)) if value.hi == 0 => Ok(value.lo),
            _ => Err(anyhow!("quote is out of range")),
        }
    }

    fn route(&self, path: &[&str]) -> Result<Vec<u8>> {
        let mut route = Vec::new();
        for contract in path {
            route.extend(stellar_strkey::Contract::from_string(contract)?.0);
        }
        Ok(route)
    }

    fn deposit(&mut self, person: &Person, user: &Account, amount: u64) -> Result<()> {
        let prepared = person
            .wallet
            .prepare_deposit(XLM, amount)
            .map_err(|error| anyhow!("{error}"))?;
        let pool = self.deployment.pool.clone();
        let call = Call {
            contract: &pool,
            function: "deposit",
            arguments: vec![
                account(&user.address)?,
                ScVal::U32(XLM),
                ScVal::U64(amount),
                bytes(&prepared.call.inner.0)?,
            ],
        };
        self.submit("deposit", user, &call)?;
        Ok(())
    }

    fn swap(&self, person: &Person, relayer: &Account, amount: u64) -> Result<SpendCall> {
        let quoted = self.quote(amount - FEE)?;
        let order = SwapOrder {
            adapter: StellarAddress::parse_contract(&self.deployment.adapter)?,
            asset_out: TOKEN,
            minimum_out: quoted - quoted / SLIPPAGE_DIVISOR,
            route: self.route(&[self.contract(XLM), self.contract(TOKEN)])?,
        };
        let terms = self.terms(relayer, FEE)?;
        let unproven = person
            .wallet
            .prepare_swap(&person.spend, (XLM, amount), &order, &terms)
            .map_err(|error| anyhow!("{error}"))?;
        Ok(unproven.prove(&SpendProver)?)
    }

    fn is_unspent(&self, call: &SpendCall) -> Result<()> {
        for nullifier in &call.spend().nullifiers {
            let spent = self.view(&self.deployment.pool, "is_spent", vec![bytes(&nullifier.0)?])?;
            ensure!(spent == ScVal::Bool(false), "a failed swap spent a nullifier");
        }
        Ok(())
    }

    fn copied_swap(&mut self, relayer: &Account, attacker: &Account, call: &SpendCall) -> Result<()> {
        let substitutions: [Substitution; 8] = [
            ("bought note", ERROR_PROOF_REJECTED, |_, call| {
                order(call)?.inner_out = Hex32([1; 32]);
                Ok(())
            }),
            ("adapter", ERROR_ADAPTER_NOT_ALLOWED, |session, call| {
                order(call)?.adapter = session.deployment.soroswap.router.clone();
                Ok(())
            }),
            ("bought asset", ERROR_SAME_ASSET, |_, call| {
                order(call)?.asset_out = XLM;
                Ok(())
            }),
            ("minimum output", ERROR_PROOF_REJECTED, |_, call| {
                order(call)?.minimum_out = Amount(1);
                Ok(())
            }),
            ("route", ERROR_PROOF_REJECTED, |session, call| {
                let (from, to) = (session.contract(XLM), session.contract(TOKEN));
                order(call)?.route = HexBytes(session.route(&[from, to, from, to])?);
                Ok(())
            }),
            ("relayer", ERROR_PROOF_REJECTED, |_, call| {
                call.spend_mut().relayer = Account::load(ATTACKER)?.address;
                Ok(())
            }),
            ("fee", ERROR_PROOF_REJECTED, |_, call| {
                call.spend_mut().fee = Amount(SWAPPED - 1);
                Ok(())
            }),
            ("expiry", ERROR_PROOF_REJECTED, |_, call| {
                call.spend_mut().expiry_ledger = u32::MAX;
                Ok(())
            }),
        ];
        for (field, expected, substitute) in substitutions {
            let mut copied = call.clone();
            substitute(self, &mut copied)?;
            let source = if field == "relayer" { attacker } else { relayer };
            self.refuse(
                &format!("copied swap proof with another {field}"),
                source,
                &copied,
                expected,
            )?;
        }
        let mut stolen = call.clone();
        stolen.spend_mut().relayer = attacker.address.clone();
        order(&mut stolen)?.inner_out = Hex32([1; 32]);
        self.refuse(
            "copied swap proof with the attacker's note and relayer",
            attacker,
            &stolen,
            ERROR_PROOF_REJECTED,
        )?;
        let redirected = SpendCall::Withdraw {
            spend: call.spend().clone(),
            recipient: relayer.address.clone(),
        };
        self.refuse(
            "swap proof used to withdraw",
            relayer,
            &redirected,
            ERROR_PROOF_REJECTED,
        )?;

        let mut prepared = self
            .chain
            .simulate(relayer, &self.pool_call(call)?)?
            .map_err(|code| anyhow!("honest swap: error {code}"))?;
        let mut tampered = call.clone();
        order(&mut tampered)?.inner_out = Hex32([1; 32]);
        prepared.replace_arguments(arguments(&tampered)?, approval(&self.context, &tampered)?)?;
        let receipt = self.chain.send(relayer, &prepared)?;
        self.record("submitted swap with a substituted bought note", receipt.measured);
        ensure!(!receipt.is_successful, "a substituted note was accepted");
        self.is_unspent(call)
    }

    fn move_price(&mut self) -> Result<()> {
        let admin = Account::load(ADMIN)?;
        let router = self.deployment.soroswap.router.clone();
        let path = list(vec![account(self.contract(XLM))?, account(self.contract(TOKEN))?])?;
        let call = Call {
            contract: &router,
            function: "swap_exact_tokens_for_tokens",
            arguments: vec![
                wide(PRICE_MOVE),
                wide(1),
                path,
                account(&admin.address)?,
                ScVal::U64(FAR_DEADLINE),
            ],
        };
        self.submit("unrelated trade on the same pair", &admin, &call)?;
        Ok(())
    }

    fn stale_swap(&mut self, relayer: &Account, call: &SpendCall) -> Result<()> {
        let prepared = self
            .chain
            .simulate(relayer, &self.pool_call(call)?)?
            .map_err(|code| anyhow!("swap before the price moves: error {code}"))?;
        let ScVal::U64(simulated) = prepared.value else {
            return Err(anyhow!("output is not a number"));
        };
        self.move_price()?;
        let receipt = self.chain.send(relayer, &prepared)?;
        let mut measured = receipt.measured;
        measured["simulated_output"] = json!(simulated);
        self.record("swap simulated before the price moved", measured);
        ensure!(receipt.is_successful, "the price move broke the swap: {}", receipt.hash);
        Ok(())
    }

    fn run(&mut self) -> Result<()> {
        let user = Account::load(USER)?;
        let relayer = Account::load(RELAYER)?;
        let attacker = Account::load(ATTACKER)?;
        let mut alice = self.person()?;
        let mut bob = self.person()?;
        self.sync(&mut alice)?;
        for _ in 0..2 {
            self.deposit(&alice, &user, DEPOSIT)?;
            self.sync_past(&mut alice)?;
        }

        let memo = memo_from_text("testnet").context("memo")?;
        let recipient =
            Address::from_text(&bob.wallet.address().to_text(), &self.context).map_err(|_| anyhow!("address"))?;
        let terms = self.terms(&relayer, 0)?;
        let transfer = alice
            .wallet
            .prepare_transfer(&alice.spend, &recipient, (XLM, PAYMENT), &memo, &terms)
            .map_err(|error| anyhow!("{error}"))?
            .prove(&SpendProver)?;
        self.spend("transfer", &relayer, &transfer)?;
        self.refuse("replayed transfer", &relayer, &transfer, ERROR_NULLIFIER_SPENT)?;
        self.sync_past(&mut alice)?;
        self.sync(&mut bob)?;
        ensure!(
            bob.wallet.balances()[0].available == u128::from(PAYMENT),
            "payment is missing"
        );

        let terms = self.terms(&relayer, FEE)?;
        let destination = StellarAddress::parse(&user.address)?;
        let withdrawal = bob
            .wallet
            .prepare_withdraw(&bob.spend, (XLM, WITHDRAWAL), &destination, &terms)
            .map_err(|error| anyhow!("{error}"))?
            .prove(&SpendProver)?;
        let mut redirected = withdrawal.clone();
        if let SpendCall::Withdraw { recipient, .. } = &mut redirected {
            recipient.clone_from(&attacker.address);
        }
        self.refuse(
            "withdrawal with another recipient",
            &relayer,
            &redirected,
            ERROR_PROOF_REJECTED,
        )?;
        self.spend("withdraw", &relayer, &withdrawal)?;
        self.sync_past(&mut alice)?;

        let swap = self.swap(&alice, &relayer, SWAPPED)?;
        self.copied_swap(&relayer, &attacker, &swap)?;
        self.spend("swap", &relayer, &swap)?;
        self.refuse("replayed swap", &relayer, &swap, ERROR_NULLIFIER_SPENT)?;
        self.sync_past(&mut alice)?;
        let swap = self.swap(&alice, &relayer, SECOND_SWAP)?;
        self.stale_swap(&relayer, &swap)?;
        self.sync_past(&mut alice)?;
        self.sync_past(&mut bob)?;
        let bought: u128 = self
            .events()?
            .iter()
            .filter(|event| event.first_leaf + 6 >= alice.wallet.next_index())
            .filter_map(|event| match &event.body {
                EventBody::Swap { got, .. } => Some(u128::from(got.0)),
                _ => None,
            })
            .sum();
        let balances = alice.wallet.balances();
        let held = balances
            .iter()
            .find(|balance| balance.asset == TOKEN)
            .context("bought notes")?;
        ensure!(
            held.available == bought,
            "bought {bought}, wallet has {}",
            held.available
        );
        println!("wallet recovered every note and its root matches the pool");
        Ok(())
    }
}

fn order(call: &mut SpendCall) -> Result<&mut api::pool::Order> {
    match call {
        SpendCall::Swap { order, .. } => Ok(order),
        _ => Err(anyhow!("not a swap")),
    }
}

fn require_local_build(hashes: &WasmHashes) -> Result<()> {
    for (name, expected) in [
        ("pool", &hashes.pool),
        ("verifier", &hashes.verifier),
        ("adapter", &hashes.adapter),
    ] {
        let path = format!("{ARTIFACTS}/{name}.wasm");
        let wasm = std::fs::read(&path).with_context(|| format!("{path}, run scripts/build-contracts first"))?;
        let hash = api::encoding::encode_hex(&Sha256::digest(&wasm));
        ensure!(hash == *expected, "the deployed {name} is not the local build");
    }
    Ok(())
}

fn main() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [deployment, output] = arguments.as_slice() else {
        return Err(anyhow!("usage: testnet-check <deployment.json> <results.json>"));
    };
    let deployment: Deployment = serde_json::from_str(&std::fs::read_to_string(deployment)?)?;
    require_local_build(&deployment.wasm_hashes)?;
    let context = PoolContext {
        network: Sha256::digest(deployment.network_passphrase.as_bytes()).into(),
        pool: StellarAddress::parse_contract(&deployment.pool)?,
        verifier: StellarAddress::parse_contract(&deployment.verifier)?,
    };
    let mut session = Session {
        chain: Chain::new(&deployment.rpc_url),
        deployment,
        context,
        records: Vec::new(),
    };
    let result = session.run();
    let output = Path::new(output);
    if let Some(directory) = output.parent() {
        std::fs::create_dir_all(directory)?;
    }
    std::fs::write(output, serde_json::to_string_pretty(&session.records)?)?;
    result?;
    println!("testnet check passed");
    Ok(())
}
