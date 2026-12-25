use core::fmt;

use api::encoding::{Amount, Hex32, HexBytes, decode_hex_array};
use api::pool::{EventBody, PoolEvent};
use client::note::commit;
use spec::hash::Digest;
use spec::note::{decode_digest, encode_digest};
use stellar_xdr::{ScMap, ScVal};

use crate::chain::field;
use crate::rpc::{EventRecord, decode_xdr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventError {
    Malformed,
    Commitment,
}

impl fmt::Display for EventError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Malformed => "pool event is malformed",
            Self::Commitment => "pool event does not match its commitment",
        })
    }
}

impl std::error::Error for EventError {}

struct Fields {
    topics: Vec<ScVal>,
    data: ScMap,
}

fn hex32(value: &ScVal) -> Result<Hex32, EventError> {
    match value {
        ScVal::Bytes(bytes) => bytes
            .as_slice()
            .try_into()
            .map(Hex32)
            .map_err(|_| EventError::Malformed),
        _ => Err(EventError::Malformed),
    }
}

impl Fields {
    fn topic(&self, position: usize) -> Result<u32, EventError> {
        match self.topics.get(position) {
            Some(ScVal::U32(value)) => Ok(*value),
            _ => Err(EventError::Malformed),
        }
    }

    fn value(&self, name: &str) -> Result<&ScVal, EventError> {
        field(&self.data, name).ok_or(EventError::Malformed)
    }

    fn digest(&self, name: &str) -> Result<Hex32, EventError> {
        hex32(self.value(name)?)
    }

    fn index(&self) -> Result<u32, EventError> {
        match self.value("first_index")? {
            ScVal::U32(value) => Ok(*value),
            _ => Err(EventError::Malformed),
        }
    }

    fn amount(&self, name: &str) -> Result<Amount, EventError> {
        match self.value(name)? {
            ScVal::U64(value) => Ok(Amount(*value)),
            _ => Err(EventError::Malformed),
        }
    }

    fn address(&self, name: &str) -> Result<String, EventError> {
        match self.value(name)? {
            ScVal::Address(address) => Ok(address.to_string()),
            _ => Err(EventError::Malformed),
        }
    }

    fn tuple<T, const LENGTH: usize>(
        &self,
        name: &str,
        convert: impl Fn(&ScVal) -> Result<T, EventError>,
    ) -> Result<[T; LENGTH], EventError> {
        match self.value(name)? {
            ScVal::Vec(Some(values)) => values
                .iter()
                .map(convert)
                .collect::<Result<Vec<_>, _>>()?
                .try_into()
                .map_err(|_| EventError::Malformed),
            _ => Err(EventError::Malformed),
        }
    }
}

fn envelope(value: &ScVal) -> Result<HexBytes, EventError> {
    match value {
        ScVal::Bytes(bytes) => Ok(HexBytes(bytes.to_vec())),
        _ => Err(EventError::Malformed),
    }
}

fn body(name: &[u8], fields: &Fields) -> Result<Option<EventBody>, EventError> {
    Ok(Some(match name {
        b"deposit" => EventBody::Deposit {
            asset: fields.topic(1)?,
            amount: fields.amount("amount")?,
            inner: fields.digest("inner")?,
            commitment: fields.digest("commitment")?,
        },
        b"transfer" => EventBody::Transfer {
            nullifiers: fields.tuple("nullifiers", hex32)?,
            commitments: fields.tuple("commitments", hex32)?,
            envelopes: fields.tuple("envelopes", envelope)?,
        },
        b"withdraw" => EventBody::Withdraw {
            nullifiers: fields.tuple("nullifiers", hex32)?,
            commitments: fields.tuple("commitments", hex32)?,
            asset: fields.topic(1)?,
            withdrawal: fields.amount("withdrawal")?,
            fee: fields.amount("fee")?,
            recipient: fields.address("recipient")?,
        },
        b"swap" => EventBody::Swap {
            nullifiers: fields.tuple("nullifiers", hex32)?,
            commitments: fields.tuple("commitments", hex32)?,
            asset_in: fields.topic(1)?,
            asset_out: fields.topic(2)?,
            withdrawal: fields.amount("withdrawal")?,
            fee: fields.amount("fee")?,
            got: fields.amount("got")?,
            inner_out: fields.digest("inner_out")?,
        },
        _ => return Ok(None),
    }))
}

pub fn decode_event(record: &EventRecord) -> Result<Option<PoolEvent>, EventError> {
    let decode = |text: &String| decode_xdr::<ScVal>(text).map_err(|_| EventError::Malformed);
    let topics = record.topic.iter().map(decode).collect::<Result<Vec<_>, _>>()?;
    let Some(ScVal::Symbol(name)) = topics.first().cloned() else {
        return Ok(None);
    };
    let ScVal::Map(Some(data)) = decode(&record.value)? else {
        return Ok(None);
    };
    let fields = Fields { topics, data };
    let Some(body) = body(name.as_slice(), &fields)? else {
        return Ok(None);
    };
    Ok(Some(PoolEvent {
        first_leaf: fields.index()?,
        ledger: record.ledger,
        transaction: Hex32(decode_hex_array(&record.tx_hash).map_err(|_| EventError::Malformed)?),
        body,
    }))
}

pub fn event_leaves(event: &PoolEvent) -> Result<Vec<Digest>, EventError> {
    let decode = |value: &Hex32| decode_digest(&value.0).map_err(|_| EventError::Malformed);
    let leaves = event
        .body
        .commitments()
        .iter()
        .map(decode)
        .collect::<Result<Vec<_>, _>>()?;
    let opened = match &event.body {
        EventBody::Deposit {
            asset, amount, inner, ..
        } => Some((inner, amount, asset)),
        EventBody::Swap {
            asset_out,
            got,
            inner_out,
            ..
        } => Some((inner_out, got, asset_out)),
        EventBody::Transfer { .. } | EventBody::Withdraw { .. } => None,
    };
    if let Some((inner, amount, asset)) = opened {
        let expected = commit(&decode(inner)?, amount.0, *asset).ok_or(EventError::Malformed)?;
        if leaves.last().map(encode_digest) != Some(encode_digest(&expected)) {
            return Err(EventError::Commitment);
        }
    }
    Ok(leaves)
}
