use std::collections::BTreeMap;
use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use api::encoding::{Amount, Hex32, HexBytes};
use api::indexer::{EVENTS_PATH, EventsResponse, MAXIMUM_EVENTS};
use api::pool::{DepositCall, EventBody, Order, PoolEvent, Spend, SpendCall};
use client::wallet::{Batch, Wallet};
use serde_json::json;
use stellar_xdr::{ReadXdr, ScAddress, ScBytes, ScMap, ScMapEntry, ScSymbol, ScVal, ScVec};

use crate::deployment::Deployment;
use crate::files::Home;
use crate::http::Http;
use crate::rpc::{Rpc, limits, number, text};

const EVENTS_PER_PAGE: usize = 1_000;
const MAXIMUM_PAGES: usize = 10_000;
const SYNC_ATTEMPTS: usize = 10;
const SYNC_PAUSE: Duration = Duration::from_secs(2);
const LEDGER_SHIFT: u32 = 32;

pub struct Chain<'a> {
    pub deployment: &'a Deployment,
    pub rpc: Rpc,
    indexer: Option<Http>,
}

fn bytes(value: &[u8]) -> Result<ScVal> {
    Ok(ScVal::Bytes(ScBytes(value.to_vec().try_into()?)))
}

fn address(value: &str) -> Result<ScVal> {
    let parsed: ScAddress = value.parse().map_err(|_| anyhow!("{value} is not an address"))?;
    Ok(ScVal::Address(parsed))
}

fn tuple(values: Vec<ScVal>) -> Result<ScVal> {
    Ok(ScVal::Vec(Some(ScVec(values.try_into()?))))
}

fn structure(fields: BTreeMap<&str, ScVal>) -> Result<ScVal> {
    let entries = fields
        .into_iter()
        .map(|(name, val)| {
            Ok(ScMapEntry {
                key: ScVal::Symbol(ScSymbol::try_from(name).map_err(|_| anyhow!("field name"))?),
                val,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(ScVal::Map(Some(ScMap(entries.try_into()?))))
}

fn encode_spend(spend: &Spend) -> Result<ScVal> {
    let pair = |values: &[Hex32; 2]| tuple(vec![bytes(&values[0].0)?, bytes(&values[1].0)?]);
    structure(BTreeMap::from([
        ("proof", bytes(&spend.proof.0)?),
        ("root", bytes(&spend.root.0)?),
        ("nullifiers", pair(&spend.nullifiers)?),
        ("commitments", pair(&spend.commitments)?),
        ("withdrawal", ScVal::U64(spend.withdrawal.0)),
        ("asset", ScVal::U32(spend.asset)),
        ("expiry_ledger", ScVal::U32(spend.expiry_ledger)),
        ("relayer", address(&spend.relayer)?),
        ("fee", ScVal::U64(spend.fee.0)),
    ]))
}

fn encode_order(order: &Order) -> Result<ScVal> {
    structure(BTreeMap::from([
        ("adapter", address(&order.adapter)?),
        ("asset_out", ScVal::U32(order.asset_out)),
        ("minimum_out", ScVal::U64(order.minimum_out.0)),
        ("inner_out", bytes(&order.inner_out.0)?),
        ("route", bytes(&order.route.0)?),
    ]))
}

pub fn encode_call(call: &SpendCall) -> Result<(&'static str, Vec<ScVal>)> {
    Ok(match call {
        SpendCall::Transfer { spend, envelopes } => {
            let envelopes = tuple(vec![bytes(&envelopes[0].0)?, bytes(&envelopes[1].0)?])?;
            ("transfer", vec![encode_spend(spend)?, envelopes])
        }
        SpendCall::Withdraw { spend, recipient } => ("withdraw", vec![encode_spend(spend)?, address(recipient)?]),
        SpendCall::Swap { spend, order } => ("swap", vec![encode_spend(spend)?, encode_order(order)?]),
    })
}

pub fn encode_deposit(from: &str, call: &DepositCall) -> Result<Vec<ScVal>> {
    Ok(vec![
        address(from)?,
        ScVal::U32(call.asset),
        ScVal::U64(call.amount.0),
        bytes(&call.inner.0)?,
    ])
}

struct Fields(BTreeMap<String, ScVal>);

impl Fields {
    fn get(&self, name: &str) -> Result<&ScVal> {
        self.0.get(name).with_context(|| format!("event lacks {name}"))
    }

    fn u32(&self, name: &str) -> Result<u32> {
        as_u32(self.get(name)?).with_context(|| format!("event field {name}"))
    }

    fn amount(&self, name: &str) -> Result<Amount> {
        match self.get(name)? {
            ScVal::U64(value) => Ok(Amount(*value)),
            _ => bail!("event field {name}"),
        }
    }

    fn digest(&self, name: &str) -> Result<Hex32> {
        as_digest(self.get(name)?)
    }

    fn list(&self, name: &str) -> Result<&[ScVal]> {
        match self.get(name)? {
            ScVal::Vec(Some(values)) => Ok(values.as_slice()),
            _ => bail!("event field {name}"),
        }
    }

    fn digests<const COUNT: usize>(&self, name: &str) -> Result<[Hex32; COUNT]> {
        let values = self.list(name)?.iter().map(as_digest).collect::<Result<Vec<_>>>()?;
        values.try_into().map_err(|_| anyhow!("event field {name}"))
    }

    fn envelopes(&self) -> Result<[HexBytes; 2]> {
        let values = self
            .list("envelopes")?
            .iter()
            .map(as_bytes)
            .collect::<Result<Vec<_>>>()?;
        values.try_into().map_err(|_| anyhow!("event field envelopes"))
    }

    fn address(&self, name: &str) -> Result<String> {
        match self.get(name)? {
            ScVal::Address(address) => Ok(address.to_string()),
            _ => bail!("event field {name}"),
        }
    }
}

fn as_u32(value: &ScVal) -> Result<u32> {
    match value {
        ScVal::U32(value) => Ok(*value),
        _ => bail!("expected a 32-bit number"),
    }
}

fn as_bytes(value: &ScVal) -> Result<HexBytes> {
    match value {
        ScVal::Bytes(bytes) => Ok(HexBytes(bytes.0.to_vec())),
        _ => bail!("expected bytes"),
    }
}

fn as_digest(value: &ScVal) -> Result<Hex32> {
    let bytes = as_bytes(value)?;
    Ok(Hex32(bytes.0.try_into().map_err(|_| anyhow!("expected 32 bytes"))?))
}

fn decode_event(topics: &[ScVal], value: ScVal) -> Result<Option<(u32, EventBody)>> {
    let [ScVal::Symbol(name), topics @ ..] = topics else {
        return Ok(None);
    };
    let name = name.0.to_utf8_string_lossy();
    if !["deposit", "transfer", "withdraw", "swap"].contains(&name.as_str()) {
        return Ok(None);
    }
    let ScVal::Map(Some(map)) = value else {
        bail!("event data is not a map");
    };
    let mut fields = BTreeMap::new();
    for entry in map.0.to_vec() {
        if let ScVal::Symbol(key) = entry.key {
            fields.insert(key.0.to_utf8_string_lossy(), entry.val);
        }
    }
    let fields = Fields(fields);
    let topic = |index: usize| as_u32(topics.get(index).context("event lacks a topic")?);
    let body = match name.as_str() {
        "deposit" => EventBody::Deposit {
            asset: topic(0)?,
            amount: fields.amount("amount")?,
            inner: fields.digest("inner")?,
            commitment: fields.digest("commitment")?,
        },
        "transfer" => EventBody::Transfer {
            nullifiers: fields.digests("nullifiers")?,
            commitments: fields.digests("commitments")?,
            envelopes: fields.envelopes()?,
        },
        "withdraw" => EventBody::Withdraw {
            nullifiers: fields.digests("nullifiers")?,
            commitments: fields.digests("commitments")?,
            asset: topic(0)?,
            withdrawal: fields.amount("withdrawal")?,
            fee: fields.amount("fee")?,
            recipient: fields.address("recipient")?,
        },
        _ => EventBody::Swap {
            nullifiers: fields.digests("nullifiers")?,
            commitments: fields.digests("commitments")?,
            asset_in: topic(0)?,
            asset_out: topic(1)?,
            withdrawal: fields.amount("withdrawal")?,
            fee: fields.amount("fee")?,
            got: fields.amount("got")?,
            inner_out: fields.digest("inner_out")?,
        },
    };
    Ok(Some((fields.u32("first_index")?, body)))
}

fn decode_entry(entry: &serde_json::Value) -> Result<Option<PoolEvent>> {
    let topics = entry["topic"]
        .as_array()
        .context("event lacks topics")?
        .iter()
        .map(|topic| Ok(ScVal::from_xdr_base64(topic.as_str().context("topic")?, limits())?))
        .collect::<Result<Vec<_>>>()?;
    let value = ScVal::from_xdr_base64(text(entry, "value")?, limits())?;
    let Some((first_leaf, body)) = decode_event(&topics, value)? else {
        return Ok(None);
    };
    Ok(Some(PoolEvent {
        first_leaf,
        ledger: number(entry, "ledger")?,
        transaction: Hex32(api::encoding::decode_hex_array(text(entry, "txHash")?)?),
        body,
    }))
}

fn cursor_ledger(cursor: &str) -> Option<u32> {
    let position: u64 = cursor.split('-').next()?.parse().ok()?;
    u32::try_from(position >> LEDGER_SHIFT).ok()
}

impl<'a> Chain<'a> {
    pub fn new(deployment: &'a Deployment, rpc_url: Option<&str>, indexer: Option<&str>) -> Result<Self> {
        let network = deployment.context()?.network;
        Ok(Self {
            rpc: Rpc::new(rpc_url.unwrap_or(&deployment.rpc_url), network)?,
            indexer: indexer.map(Http::new).transpose()?,
            deployment,
        })
    }

    fn cache_name(&self) -> String {
        format!("chain-{}.json", self.deployment.pool)
    }

    pub fn load(&self, home: &Home, wallet: &mut Wallet) -> Result<()> {
        let Some(bytes) = home.read(&self.cache_name())? else {
            return Ok(());
        };
        let applied = serde_json::from_slice::<Batch>(&bytes).map(|batch| wallet.apply(&batch));
        if !matches!(applied, Ok(Ok(()))) {
            eprintln!("The local chain copy is damaged and will be downloaded again.");
        }
        Ok(())
    }

    fn store(&self, home: &Home, batch: Batch) -> Result<()> {
        let mut events = match home.read(&self.cache_name())? {
            Some(bytes) => serde_json::from_slice::<Batch>(&bytes)
                .map(|stored| stored.events)
                .unwrap_or_default(),
            None => Vec::new(),
        };
        let first = batch.events.first().map_or(batch.next_index, |event| event.first_leaf);
        events.retain(|event| event.first_leaf < first);
        events.extend(batch.events.iter().cloned());
        let stored = Batch { events, ..batch };
        home.write(&self.cache_name(), &serde_json::to_vec(&stored)?)
    }

    pub fn sync(&self, home: &Home, wallet: &mut Wallet) -> Result<()> {
        let mut last_error = anyhow!("the chain kept changing");
        for attempt in 0..SYNC_ATTEMPTS {
            if attempt > 0 {
                sleep(SYNC_PAUSE);
            }
            let (next_index, first_ledger) = self.rpc.view(&self.deployment.pool, "next_index")?;
            let (root, second_ledger) = self.rpc.view(&self.deployment.pool, "root")?;
            let ledger = first_ledger.min(second_ledger);
            if ledger < wallet.ledger() {
                last_error = anyhow!("the RPC server is behind, at ledger {ledger}");
                continue;
            }
            let next_index = as_u32(&next_index)?;
            let batch = Batch {
                events: self.events(wallet, next_index)?,
                next_index,
                root: as_digest(&root)?,
                ledger,
            };
            match wallet.apply(&batch) {
                Ok(()) => return self.store(home, batch),
                Err(error) => last_error = error.into(),
            }
        }
        let hint = if self.indexer.is_some() {
            "the indexer does not agree with the chain"
        } else {
            "RPC keeps events for about seven days, use --indexer for older pools"
        };
        Err(last_error.context(hint))
    }

    fn events(&self, wallet: &Wallet, next_index: u32) -> Result<Vec<PoolEvent>> {
        let is_needed = |event: &PoolEvent| (wallet.next_index()..next_index).contains(&event.first_leaf);
        if wallet.next_index() >= next_index {
            return Ok(Vec::new());
        }
        let mut recent = self.rpc_events(wallet.ledger().max(self.deployment.deployed_ledger))?;
        recent.retain(is_needed);
        let first = recent.first().map_or(next_index, |event| event.first_leaf);
        let Some(indexer) = self.indexer.as_ref().filter(|_| first > wallet.next_index()) else {
            return Ok(recent);
        };
        let mut events = indexed_events(indexer, wallet.next_index())?;
        events.retain(|event| is_needed(event) && event.first_leaf < first);
        eprintln!(
            "RPC no longer has {} events. The indexer supplied them; it could hide payments or falsify spends.",
            events.len()
        );
        events.extend(recent);
        Ok(events)
    }

    fn rpc_events(&self, from: u32) -> Result<Vec<PoolEvent>> {
        let health = self.rpc.call("getHealth", &json!({}))?;
        let oldest = number(&health, "oldestLedger")?.saturating_add(1);
        let start = from.min(number(&health, "latestLedger")?).max(oldest);
        let mut events = Vec::new();
        let filters = json!([{"type": "contract", "contractIds": [self.deployment.pool]}]);
        let mut request = json!({
            "startLedger": start,
            "filters": filters,
            "pagination": {"limit": EVENTS_PER_PAGE},
        });
        for _ in 0..MAXIMUM_PAGES {
            let page = self.rpc.call("getEvents", &request)?;
            let entries = page["events"].as_array().context("RPC answer lacks events")?;
            for entry in entries {
                events.extend(decode_entry(entry)?);
            }
            let cursor = text(&page, "cursor")?;
            let is_last =
                cursor_ledger(cursor).is_none_or(|ledger| ledger >= number(&page, "latestLedger").unwrap_or(0));
            if entries.len() < EVENTS_PER_PAGE && is_last {
                return Ok(events);
            }
            request = json!({
                "filters": filters,
                "pagination": {"limit": EVENTS_PER_PAGE, "cursor": cursor},
            });
        }
        bail!("RPC returned too many pages of events")
    }
}

fn indexed_events(indexer: &Http, first: u32) -> Result<Vec<PoolEvent>> {
    let mut events: Vec<PoolEvent> = Vec::new();
    let mut from = first;
    for _ in 0..MAXIMUM_PAGES {
        let path = format!("{EVENTS_PATH}?from={from}&limit={MAXIMUM_EVENTS}");
        let page: EventsResponse = indexer.get(&path)?;
        let Some(last) = page.events.last() else {
            return Ok(events);
        };
        let count = u32::try_from(last.body.commitments().len())?;
        let next = last.first_leaf.checked_add(count).context("indexer position")?;
        ensure!(next > from, "the indexer repeats events");
        from = next;
        events.extend(page.events);
        if from >= page.next_index {
            return Ok(events);
        }
    }
    bail!("the indexer returned too many pages of events")
}
