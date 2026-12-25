use anyhow::{Context, Result, anyhow, bail};
use api::encoding::{Amount, Hex32, HexBytes};
use api::pool::{EventBody, Order, PoolEvent, Spend, SpendCall};
use client::context::{PoolContext, keccak};
use client::request::binding;
use p3_field::PrimeField32;
use serde_json::Value;
use spec::note::{self, VALUE_LIMBS};
use stellar_xdr::{Int128Parts, ScBytes, ScMap, ScMapEntry, ScSymbol, ScVal, ScVec};

use crate::chain::address;

pub fn bytes(value: &[u8]) -> Result<ScVal> {
    Ok(ScVal::Bytes(ScBytes(value.to_vec().try_into()?)))
}

pub fn account(text: &str) -> Result<ScVal> {
    Ok(ScVal::Address(address(text)?))
}

pub fn wide(value: u64) -> ScVal {
    ScVal::I128(Int128Parts { hi: 0, lo: value })
}

pub fn list(values: Vec<ScVal>) -> Result<ScVal> {
    Ok(ScVal::Vec(Some(ScVec(values.try_into()?))))
}

fn pair(values: &[Hex32; 2]) -> Result<ScVal> {
    list(vec![bytes(&values[0].0)?, bytes(&values[1].0)?])
}

fn record(fields: Vec<(&str, ScVal)>) -> Result<ScVal> {
    let entries = fields
        .into_iter()
        .map(|(name, val)| {
            let key = ScVal::Symbol(ScSymbol::try_from(name).map_err(|_| anyhow!("field name"))?);
            Ok(ScMapEntry { key, val })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(ScVal::Map(Some(ScMap(entries.try_into()?))))
}

fn spend_value(spend: &Spend) -> Result<ScVal> {
    record(vec![
        ("asset", ScVal::U32(spend.asset)),
        ("commitments", pair(&spend.commitments)?),
        ("expiry_ledger", ScVal::U32(spend.expiry_ledger)),
        ("fee", ScVal::U64(spend.fee.0)),
        ("nullifiers", pair(&spend.nullifiers)?),
        ("proof", bytes(&spend.proof.0)?),
        ("relayer", account(&spend.relayer)?),
        ("root", bytes(&spend.root.0)?),
        ("withdrawal", ScVal::U64(spend.withdrawal.0)),
    ])
}

fn order_value(order: &Order) -> Result<ScVal> {
    record(vec![
        ("adapter", account(&order.adapter)?),
        ("asset_out", ScVal::U32(order.asset_out)),
        ("inner_out", bytes(&order.inner_out.0)?),
        ("minimum_out", ScVal::U64(order.minimum_out.0)),
        ("route", bytes(&order.route.0)?),
    ])
}

pub fn function(call: &SpendCall) -> &'static str {
    match call {
        SpendCall::Transfer { .. } => "transfer",
        SpendCall::Withdraw { .. } => "withdraw",
        SpendCall::Swap { .. } => "swap",
    }
}

pub fn arguments(call: &SpendCall) -> Result<Vec<ScVal>> {
    let second = match call {
        SpendCall::Transfer { envelopes, .. } => list(vec![bytes(&envelopes[0].0)?, bytes(&envelopes[1].0)?])?,
        SpendCall::Withdraw { recipient, .. } => account(recipient)?,
        SpendCall::Swap { order, .. } => order_value(order)?,
    };
    Ok(vec![spend_value(call.spend())?, second])
}

pub fn public_values(context: &PoolContext, call: &SpendCall) -> Result<Vec<u8>> {
    let spend = call.spend();
    let binding = binding(context, call).map_err(|error| anyhow!("{error}"))?;
    let mut elements = vec![0u32; VALUE_LIMBS];
    elements.extend(note::limbs(spend.withdrawal.0).map(|limb| limb.as_canonical_u32()));
    elements.push(spend.asset);
    elements.extend(
        binding
            .chunks_exact(2)
            .map(|pair| u32::from(u16::from_be_bytes([pair[0], pair[1]]))),
    );
    let mut bytes = spend.root.0.to_vec();
    for digest in spend.nullifiers.iter().chain(&spend.commitments) {
        bytes.extend(digest.0);
    }
    bytes.extend(elements.iter().flat_map(|element| element.to_le_bytes()));
    Ok(bytes)
}

pub fn approval(context: &PoolContext, call: &SpendCall) -> Result<ScVal> {
    bytes(&keccak(&public_values(context, call)?))
}

struct Fields<'a> {
    topics: &'a Value,
    entries: &'a Vec<Value>,
}

impl<'a> Fields<'a> {
    fn get(&self, name: &str) -> Result<&'a Value> {
        self.entries
            .iter()
            .find(|entry| entry["key"]["symbol"] == name)
            .map(|entry| &entry["val"])
            .with_context(|| format!("event field {name}"))
    }

    fn number(&self, name: &str) -> Result<u32> {
        Ok(u32::try_from(self.get(name)?["u32"].as_u64().context("u32")?)?)
    }

    fn topic(&self, index: usize) -> Result<u32> {
        Ok(u32::try_from(self.topics[index]["u32"].as_u64().context("topic")?)?)
    }

    fn amount(&self, name: &str) -> Result<Amount> {
        let value = &self.get(name)?["u64"];
        let parsed = value.as_u64().or_else(|| value.as_str()?.parse().ok());
        Ok(Amount(parsed.context("u64")?))
    }

    fn hash(&self, name: &str) -> Result<Hex32> {
        hash(self.get(name)?)
    }

    fn hashes<const LENGTH: usize>(&self, name: &str) -> Result<[Hex32; LENGTH]> {
        let values = self.get(name)?["vec"].as_array().context("vec")?;
        let hashes: Vec<Hex32> = values.iter().map(hash).collect::<Result<_>>()?;
        hashes.try_into().map_err(|_| anyhow!("length of {name}"))
    }
}

fn hash(value: &Value) -> Result<Hex32> {
    serde_json::from_value(value["bytes"].clone()).context("32 bytes")
}

pub fn event(raw: &Value) -> Result<Option<PoolEvent>> {
    let topics = &raw["topicJson"];
    let entries = raw["valueJson"]["map"].as_array().context("event data")?;
    let fields = Fields { topics, entries };
    let body = match topics[0]["symbol"].as_str().context("event name")? {
        "deposit" => EventBody::Deposit {
            asset: fields.topic(1)?,
            amount: fields.amount("amount")?,
            inner: fields.hash("inner")?,
            commitment: fields.hash("commitment")?,
        },
        "transfer" => {
            let envelopes = fields.get("envelopes")?["vec"].as_array().context("envelopes")?;
            let envelopes: Vec<HexBytes> = envelopes
                .iter()
                .map(|envelope| serde_json::from_value(envelope["bytes"].clone()))
                .collect::<Result<_, _>>()?;
            EventBody::Transfer {
                nullifiers: fields.hashes("nullifiers")?,
                commitments: fields.hashes("commitments")?,
                envelopes: envelopes.try_into().map_err(|_| anyhow!("two envelopes"))?,
            }
        }
        "withdraw" => EventBody::Withdraw {
            nullifiers: fields.hashes("nullifiers")?,
            commitments: fields.hashes("commitments")?,
            asset: fields.topic(1)?,
            withdrawal: fields.amount("withdrawal")?,
            fee: fields.amount("fee")?,
            recipient: fields.get("recipient")?["address"]
                .as_str()
                .context("recipient")?
                .to_owned(),
        },
        "swap" => EventBody::Swap {
            nullifiers: fields.hashes("nullifiers")?,
            commitments: fields.hashes("commitments")?,
            asset_in: fields.topic(1)?,
            asset_out: fields.topic(2)?,
            withdrawal: fields.amount("withdrawal")?,
            fee: fields.amount("fee")?,
            got: fields.amount("got")?,
            inner_out: fields.hash("inner_out")?,
        },
        "asset_listed" | "adapter_set" | "deposits_paused" | "swaps_paused" => return Ok(None),
        name => bail!("unknown event {name}"),
    };
    Ok(Some(PoolEvent {
        first_leaf: fields.number("first_index")?,
        ledger: u32::try_from(raw["ledger"].as_u64().context("ledger")?)?,
        transaction: serde_json::from_value(raw["txHash"].clone())?,
        body,
    }))
}
