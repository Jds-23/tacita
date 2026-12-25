use core::cmp::Reverse;
use core::fmt;

use api::encoding::{Amount, Hex32, HexBytes, encode_hex};
use api::pool::{DepositCall, Order, Spend, SpendCall};
use spec::binding::{Context, Hash, Operation, swap_body, transfer_body};
use spec::hash::Digest;
use spec::note::{self, DIGEST_BYTES, EMPTY_LEAF, PRIVATE_ASSET, TREE_DEPTH, encode_digest};

use crate::address::Address;
use crate::context::{PoolContext, StellarAddress, keccak};
use crate::envelope::{EnvelopeError, Memo, NotePlaintext, seal};
use crate::history::encode_change_memo;
use crate::keys::{DEPOSIT_GAP_LIMIT, OutputLabel, SpendKey};
use crate::note::{asset_element, commit};
use crate::pending::{Hold, Intent, MAXIMUM_EXPIRY_LEDGERS, minutes_until};
use crate::random::{RandomnessUnavailable, random_blinding, random_gap_offset, random_position};
use crate::secret::SecretDigest;
use crate::select::{Candidate, Selection, select};
use crate::tree::Path;
use crate::wallet::{SPEND_OUTPUTS, Wallet};

pub const SPEND_INPUTS: usize = 2;
pub const BINDING_LIMBS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestError {
    Insufficient { available: u128 },
    NeedsConsolidation { transfers: usize },
    ChangeTooLarge,
    ZeroAmount,
    FeeTooHigh,
    InvalidAsset,
    SameAsset,
    ZeroMinimum,
    Expired,
    WrongSpendKey,
    InvalidRecipient,
    TooManyPendingDeposits,
    Envelope(EnvelopeError),
    MalformedCall,
    TooManyDuplicates,
    AnotherPool,
    ExpiryTooFar,
    Unresolved { id: Hex32, expiry_ledger: u32, ledger: u32 },
    Restored { expiry_ledger: u32, ledger: u32 },
    UnknownRetry,
    RetryAsset,
    NotesReserved,
    UnknownNotes,
    ReusedInputs,
    RandomnessUnavailable,
}

impl fmt::Display for RequestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Insufficient { available } => write!(formatter, "insufficient funds, {available} available"),
            Self::NeedsConsolidation { transfers } => {
                write!(
                    formatter,
                    "funds are in too many notes, merge them with {transfers} transfers first"
                )
            }
            Self::ChangeTooLarge => formatter.write_str("change does not fit in one note"),
            Self::ZeroAmount => formatter.write_str("amount is zero"),
            Self::FeeTooHigh => formatter.write_str("fee is not below the withdrawal"),
            Self::InvalidAsset => formatter.write_str("asset is not valid"),
            Self::SameAsset => formatter.write_str("swap needs two different assets"),
            Self::ZeroMinimum => formatter.write_str("minimum output is zero"),
            Self::Expired => formatter.write_str("expiry ledger has passed"),
            Self::WrongSpendKey => formatter.write_str("spend key does not match this wallet"),
            Self::InvalidRecipient => formatter.write_str("recipient is not allowed"),
            Self::TooManyPendingDeposits => formatter.write_str("too many deposits are pending"),
            Self::Envelope(error) => error.fmt(formatter),
            Self::MalformedCall => formatter.write_str("call has a malformed field"),
            Self::TooManyDuplicates => formatter.write_str("every swap output for this note was already inserted"),
            Self::AnotherPool => formatter.write_str("the recipient address belongs to another pool or network"),
            Self::ExpiryTooFar => {
                write!(
                    formatter,
                    "the expiry is more than {MAXIMUM_EXPIRY_LEDGERS} ledgers ahead"
                )
            }
            Self::Unresolved {
                id,
                expiry_ledger,
                ledger,
            } => write!(
                formatter,
                "an earlier payment was sent and may still be executed until ledger {expiry_ledger}, about {} minutes from now. \
                 Wait for it, retry it (id {}), or say that this is a separate payment",
                minutes_until(*expiry_ledger, *ledger),
                encode_hex(&id.0)
            ),
            Self::Restored { expiry_ledger, ledger } => write!(
                formatter,
                "this wallet was restored, so a payment it does not know may still be executed until ledger {expiry_ledger}, \
                 about {} minutes from now. Wait, or say that this is a separate payment",
                minutes_until(*expiry_ledger, *ledger)
            ),
            Self::UnknownRetry => {
                formatter.write_str("no unresolved payment has this id, sync and look at the history")
            }
            Self::RetryAsset => formatter.write_str("a retry must spend the same asset as the first attempt"),
            Self::NotesReserved => formatter.write_str("these notes are reserved by another payment"),
            Self::UnknownNotes => formatter.write_str("the call spends no unspent note of this wallet"),
            Self::ReusedInputs => formatter.write_str("these notes need to be merged before they are used again"),
            Self::RandomnessUnavailable => RandomnessUnavailable.fmt(formatter),
        }
    }
}

impl std::error::Error for RequestError {}

impl From<RandomnessUnavailable> for RequestError {
    fn from(_: RandomnessUnavailable) -> Self {
        Self::RandomnessUnavailable
    }
}

impl From<EnvelopeError> for RequestError {
    fn from(error: EnvelopeError) -> Self {
        Self::Envelope(error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terms {
    pub relayer: StellarAddress,
    pub fee: u64,
    pub expiry_ledger: u32,
    pub intent: Intent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapOrder {
    pub adapter: StellarAddress,
    pub asset_out: u32,
    pub minimum_out: u64,
    pub route: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedDeposit {
    pub counter: u32,
    pub call: DepositCall,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub root: Digest,
    pub nullifiers: [Digest; SPEND_INPUTS],
    pub commitments: [Digest; SPEND_OUTPUTS as usize],
    pub withdrawal: u64,
    pub asset: u32,
    pub binding: Hash,
}

pub fn limbs(binding: &Hash) -> [u16; BINDING_LIMBS] {
    core::array::from_fn(|index| u16::from_be_bytes([binding[2 * index], binding[2 * index + 1]]))
}

pub struct InputWitness {
    pub value: u64,
    pub blinding: SecretDigest,
    pub leaf_index: u32,
    pub path: Path,
    pub dummy: bool,
}

pub struct OutputWitness {
    pub owner: Digest,
    pub value: u64,
    pub blinding: SecretDigest,
}

pub struct SpendWitness {
    pub asset: u32,
    pub spend_key: SpendKey,
    pub nullifier_key: SecretDigest,
    pub inputs: [InputWitness; SPEND_INPUTS],
    pub outputs: [OutputWitness; SPEND_OUTPUTS as usize],
}

pub trait Prover {
    type Error;

    fn prove(&self, statement: &Statement, witness: &SpendWitness) -> Result<Vec<u8>, Self::Error>;
}

pub struct UnprovenSpend {
    statement: Statement,
    witness: SpendWitness,
    call: SpendCall,
}

impl UnprovenSpend {
    pub fn statement(&self) -> &Statement {
        &self.statement
    }

    pub fn witness(&self) -> &SpendWitness {
        &self.witness
    }

    pub fn call_without_proof(&self) -> &SpendCall {
        &self.call
    }

    pub fn prove<P: Prover>(self, prover: &P) -> Result<SpendCall, P::Error> {
        let proof = prover.prove(&self.statement, &self.witness)?;
        let mut call = self.call;
        call.spend_mut().proof = HexBytes(proof);
        Ok(call)
    }
}

pub fn binding(context: &PoolContext, call: &SpendCall) -> Result<Hash, RequestError> {
    let parse = |text: &str| StellarAddress::parse(text).map_err(|_| RequestError::MalformedCall);
    let (operation, body) = match call {
        SpendCall::Transfer { envelopes, .. } => {
            let hashes = [keccak(&envelopes[0].0), keccak(&envelopes[1].0)];
            (Operation::Transfer, keccak(&transfer_body(&hashes)))
        }
        SpendCall::Withdraw { recipient, .. } => (Operation::Withdraw, keccak(parse(recipient)?.text())),
        SpendCall::Swap { order, .. } => {
            let body = swap_body(
                parse(&order.adapter)?.text(),
                order.asset_out,
                order.minimum_out.0,
                &order.inner_out.0,
                &keccak(&order.route.0),
            );
            (Operation::Swap, keccak(&body))
        }
    };
    let spend = call.spend();
    let relayer = parse(&spend.relayer)?;
    let context = Context {
        network: &context.network,
        pool: context.pool.text(),
        verifier: context.verifier.text(),
        operation,
        expiry_ledger: spend.expiry_ledger,
        relayer: relayer.text(),
        fee: spend.fee.0,
        body: &body,
    };
    Ok(keccak(&context.encode()))
}

struct Inputs {
    witnesses: [InputWitness; SPEND_INPUTS],
    nullifiers: [Digest; SPEND_INPUTS],
    total: u128,
}

impl Inputs {
    fn first(&self) -> [u8; DIGEST_BYTES] {
        encode_digest(&self.nullifiers[0])
    }

    fn change(&self, amount: u64) -> Result<u64, RequestError> {
        let change = self
            .total
            .checked_sub(u128::from(amount))
            .ok_or(RequestError::Insufficient { available: self.total })?;
        u64::try_from(change).map_err(|_| RequestError::ChangeTooLarge)
    }
}

impl Wallet {
    pub fn select(&self, asset: u32, amount: u64, intent: &Intent) -> Result<Selection, RequestError> {
        let _ = asset_element(asset).ok_or(RequestError::InvalidAsset)?;
        let selection = match intent {
            Intent::New => {
                self.require_resolved()?;
                self.select_free(asset, amount)
            }
            Intent::Separate => self.select_free(asset, amount),
            Intent::Retry { id } => self.select_again(asset, amount, id)?,
        };
        Ok(self.refresh(selection))
    }

    fn require_resolved(&self) -> Result<(), RequestError> {
        let ledger = self.ledger();
        if let Some(latest) = self.unresolved().max_by_key(|spend| spend.expiry_ledger) {
            return Err(RequestError::Unresolved {
                id: latest.id,
                expiry_ledger: latest.expiry_ledger,
                ledger,
            });
        }
        let expiry_ledger = match self.pending().hold {
            Hold::Clear => return Ok(()),
            Hold::Undated => ledger.saturating_add(MAXIMUM_EXPIRY_LEDGERS),
            Hold::Until { ledger } => ledger,
        };
        Err(RequestError::Restored { expiry_ledger, ledger })
    }

    fn select_free(&self, asset: u32, amount: u64) -> Selection {
        let candidates = self
            .notes()
            .iter()
            .enumerate()
            .filter(|(_, note)| note.asset == asset && note.spent_ledger.is_none() && !self.is_pending(&note.nullifier))
            .map(|(index, note)| Candidate {
                index,
                value: note.value,
            })
            .collect();
        select(candidates, amount)
    }

    fn select_again(&self, asset: u32, amount: u64, id: &Hex32) -> Result<Selection, RequestError> {
        let (mut own, mut others) = (Vec::new(), Vec::new());
        for spend in &self.pending().spends {
            let group = if spend.id == *id { &mut own } else { &mut others };
            group.extend(spend.nullifiers);
        }
        let unspent = || {
            self.notes()
                .iter()
                .enumerate()
                .filter(|(_, note)| note.spent_ledger.is_none())
        };
        let (anchor, kept) = unspent()
            .find(|(_, note)| own.contains(id) && note.nullifier == id.0)
            .ok_or(RequestError::UnknownRetry)?;
        if kept.asset != asset {
            return Err(RequestError::RetryAsset);
        }
        if kept.value >= amount {
            return Ok(Selection::Single(anchor));
        }
        let mut partners: Vec<_> = unspent()
            .filter(|(index, note)| *index != anchor && note.asset == asset && !others.contains(&Hex32(note.nullifier)))
            .collect();
        let total = |value: u64| u128::from(kept.value) + u128::from(value);
        let partner = partners
            .iter()
            .filter(|(_, note)| total(note.value) >= u128::from(amount))
            .min_by_key(|(_, note)| (!own.contains(&Hex32(note.nullifier)), note.value));
        if let Some((index, _)) = partner {
            return Ok(Selection::Pair([anchor, *index]));
        }
        partners.sort_unstable_by_key(|(_, note)| Reverse(note.value));
        let mut available = u128::from(kept.value);
        for (count, (_, note)) in partners.iter().enumerate() {
            available += u128::from(note.value);
            if available >= u128::from(amount) {
                return Ok(Selection::Consolidate {
                    merge: vec![anchor, partners[0].0],
                    transfers: count.max(1),
                });
            }
        }
        Ok(Selection::Insufficient { available })
    }

    fn refresh(&self, selection: Selection) -> Selection {
        let is_used = |notes: &[usize]| {
            notes.len() == SPEND_INPUTS
                && notes
                    .iter()
                    .all(|index| self.was_first(&self.notes()[*index].nullifier))
        };
        match selection {
            Selection::Pair(pair) if is_used(&pair) => Selection::Consolidate {
                merge: vec![pair[0]],
                transfers: 1,
            },
            Selection::Consolidate { mut merge, transfers } if is_used(&merge) => {
                merge.truncate(1);
                Selection::Consolidate {
                    merge,
                    transfers: transfers.saturating_add(1),
                }
            }
            selection => selection,
        }
    }

    pub fn prepare_deposit(&self, asset: u32, amount: u64) -> Result<PreparedDeposit, RequestError> {
        if amount == 0 {
            return Err(RequestError::ZeroAmount);
        }
        let _ = asset_element(asset).ok_or(RequestError::InvalidAsset)?;
        let start = random_gap_offset()?;
        let counter = (0..DEPOSIT_GAP_LIMIT)
            .filter_map(|step| self.next_deposit().checked_add((start + step) % DEPOSIT_GAP_LIMIT))
            .find(|counter| self.pending().deposits.iter().all(|(pending, _)| pending != counter))
            .ok_or(RequestError::TooManyPendingDeposits)?;
        let blinding = self.viewing().deposit_blinding(counter);
        let inner = note::inner(self.address().owner(), &blinding.expose());
        Ok(PreparedDeposit {
            counter,
            call: DepositCall {
                asset,
                amount: Amount(amount),
                inner: Hex32(encode_digest(&inner)),
            },
        })
    }

    pub fn prepare_transfer(
        &self,
        spend_key: &SpendKey,
        recipient: &Address,
        (asset, amount): (u32, u64),
        memo: &Memo,
        terms: &Terms,
    ) -> Result<UnprovenSpend, RequestError> {
        if amount == 0 {
            return Err(RequestError::ZeroAmount);
        }
        let selected = self.choose(asset, amount, &terms.intent)?;
        self.transfer_from(spend_key, recipient, (asset, amount), &selected, memo, terms)
    }

    pub fn prepare_consolidation(
        &self,
        spend_key: &SpendKey,
        (asset, amount): (u32, u64),
        terms: &Terms,
    ) -> Result<Option<UnprovenSpend>, RequestError> {
        match self.select(asset, amount, &terms.intent)? {
            Selection::Single(_) | Selection::Pair(_) => Ok(None),
            Selection::Insufficient { available } => Err(RequestError::Insufficient { available }),
            Selection::Consolidate { merge, .. } => {
                let total: u128 = merge.iter().map(|index| u128::from(self.notes()[*index].value)).sum();
                let merged = u64::try_from(total).map_err(|_| RequestError::ChangeTooLarge)?;
                let memo = encode_change_memo(self.address().id(), merged);
                self.transfer_from(spend_key, self.address(), (asset, merged), &merge, &memo, terms)
                    .map(Some)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn transfer_from(
        &self,
        spend_key: &SpendKey,
        recipient: &Address,
        (asset, amount): (u32, u64),
        selected: &[usize],
        memo: &Memo,
        terms: &Terms,
    ) -> Result<UnprovenSpend, RequestError> {
        if terms.fee != 0 {
            return Err(RequestError::FeeTooHigh);
        }
        if !recipient.belongs_to(self.context()) {
            return Err(RequestError::AnotherPool);
        }
        let inputs = self.inputs(selected, asset)?;
        let change = inputs.change(amount)?;
        let payment_position = random_position()?;
        let first = inputs.first();
        let mut envelopes = [HexBytes(Vec::new()), HexBytes(Vec::new())];
        let mut outputs = Vec::with_capacity(usize::from(SPEND_OUTPUTS));
        for (index, position) in (0..SPEND_OUTPUTS).zip(0usize..) {
            let is_payment = position == payment_position;
            let (address, value, blinding, memo) = if is_payment {
                (recipient, amount, random_blinding()?, *memo)
            } else {
                let blinding = self.viewing().output_blinding(OutputLabel::Transfer, &first, index);
                let memo = encode_change_memo(recipient.id(), amount);
                (self.address(), change, blinding, memo)
            };
            let output = OutputWitness {
                owner: *address.owner(),
                value,
                blinding,
            };
            let plaintext = NotePlaintext {
                asset,
                value,
                blinding: output.blinding.clone(),
                memo,
            };
            let commitment = encode_digest(&output.commitment(asset)?);
            envelopes[position] = HexBytes(seal(self.context(), address, &commitment, &plaintext)?);
            outputs.push(output);
        }
        self.assemble(spend_key, asset, inputs, outputs, 0, terms, |spend| {
            SpendCall::Transfer { spend, envelopes }
        })
    }

    pub fn prepare_withdraw(
        &self,
        spend_key: &SpendKey,
        (asset, withdrawal): (u32, u64),
        recipient: &StellarAddress,
        terms: &Terms,
    ) -> Result<UnprovenSpend, RequestError> {
        if *recipient == self.context().pool {
            return Err(RequestError::InvalidRecipient);
        }
        let (inputs, outputs) = self.public_spend((asset, withdrawal), OutputLabel::Withdraw, terms)?;
        let recipient = recipient.to_string();
        self.assemble(spend_key, asset, inputs, outputs, withdrawal, terms, |spend| {
            SpendCall::Withdraw { spend, recipient }
        })
    }

    pub fn prepare_swap(
        &self,
        spend_key: &SpendKey,
        (asset, withdrawal): (u32, u64),
        order: &SwapOrder,
        terms: &Terms,
    ) -> Result<UnprovenSpend, RequestError> {
        if order.asset_out == asset {
            return Err(RequestError::SameAsset);
        }
        let _ = asset_element(order.asset_out).ok_or(RequestError::InvalidAsset)?;
        if order.minimum_out == 0 {
            return Err(RequestError::ZeroMinimum);
        }
        let (inputs, outputs) = self.public_spend((asset, withdrawal), OutputLabel::Swap, terms)?;
        let inner_out = self
            .unused_swap_inner(&inputs.first())
            .ok_or(RequestError::TooManyDuplicates)?;
        let order = Order {
            adapter: order.adapter.to_string(),
            asset_out: order.asset_out,
            minimum_out: Amount(order.minimum_out),
            inner_out: Hex32(inner_out),
            route: HexBytes(order.route.clone()),
        };
        self.assemble(spend_key, asset, inputs, outputs, withdrawal, terms, |spend| {
            SpendCall::Swap { spend, order }
        })
    }

    fn choose(&self, asset: u32, amount: u64, intent: &Intent) -> Result<Vec<usize>, RequestError> {
        match self.select(asset, amount, intent)? {
            Selection::Single(index) => Ok(vec![index]),
            Selection::Pair(pair) => Ok(pair.to_vec()),
            Selection::Consolidate { transfers, .. } => Err(RequestError::NeedsConsolidation { transfers }),
            Selection::Insufficient { available } => Err(RequestError::Insufficient { available }),
        }
    }

    fn public_spend(
        &self,
        (asset, withdrawal): (u32, u64),
        label: OutputLabel,
        terms: &Terms,
    ) -> Result<(Inputs, Vec<OutputWitness>), RequestError> {
        if withdrawal == 0 {
            return Err(RequestError::ZeroAmount);
        }
        if terms.fee >= withdrawal {
            return Err(RequestError::FeeTooHigh);
        }
        let selected = self.choose(asset, withdrawal, &terms.intent)?;
        let inputs = self.inputs(&selected, asset)?;
        let change = inputs.change(withdrawal)?;
        let change_position = random_position()?;
        let first = inputs.first();
        let outputs = (0..SPEND_OUTPUTS)
            .zip(0usize..)
            .map(|(index, position)| OutputWitness {
                owner: *self.address().owner(),
                value: if position == change_position { change } else { 0 },
                blinding: self.viewing().output_blinding(label, &first, index),
            })
            .collect();
        Ok((inputs, outputs))
    }

    fn inputs(&self, selected: &[usize], asset: u32) -> Result<Inputs, RequestError> {
        if selected.is_empty() || selected.len() > SPEND_INPUTS {
            return Err(RequestError::UnknownNotes);
        }
        let owner = self.address().owner();
        let mut total = 0u128;
        let mut input = |slot: usize| -> Result<(InputWitness, Digest), RequestError> {
            let witness = if let Some(index) = selected.get(slot) {
                let note = &self.notes()[*index];
                if note.asset != asset {
                    return Err(RequestError::InvalidAsset);
                }
                total += u128::from(note.value);
                let path = self.tree().path(note.leaf_index as usize);
                InputWitness {
                    value: note.value,
                    blinding: note.blinding.clone(),
                    leaf_index: note.leaf_index,
                    path: path.map_err(|_| RequestError::MalformedCall)?,
                    dummy: false,
                }
            } else {
                InputWitness {
                    value: 0,
                    blinding: random_blinding()?,
                    leaf_index: 0,
                    path: [EMPTY_LEAF; TREE_DEPTH],
                    dummy: true,
                }
            };
            let inner = note::inner(owner, &witness.blinding.expose());
            let commitment = commit(&inner, witness.value, asset).ok_or(RequestError::InvalidAsset)?;
            let nullifier = note::nullifier(&self.viewing().nullifier_key(), &commitment);
            Ok((witness, nullifier))
        };
        let (first, first_nullifier) = input(0)?;
        let (second, second_nullifier) = input(1)?;
        let (witnesses, nullifiers) = if self.was_first(&encode_digest(&first_nullifier)) {
            ([second, first], [second_nullifier, first_nullifier])
        } else {
            ([first, second], [first_nullifier, second_nullifier])
        };
        if nullifiers[0] == nullifiers[1] || self.was_first(&encode_digest(&nullifiers[0])) {
            return Err(RequestError::ReusedInputs);
        }
        Ok(Inputs {
            witnesses,
            nullifiers,
            total,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        &self,
        spend_key: &SpendKey,
        asset: u32,
        inputs: Inputs,
        outputs: Vec<OutputWitness>,
        withdrawal: u64,
        terms: &Terms,
        into_call: impl FnOnce(Spend) -> SpendCall,
    ) -> Result<UnprovenSpend, RequestError> {
        if spend_key.authority() != self.viewing().authority() {
            return Err(RequestError::WrongSpendKey);
        }
        if terms.expiry_ledger < self.ledger() {
            return Err(RequestError::Expired);
        }
        if terms.expiry_ledger > self.ledger().saturating_add(MAXIMUM_EXPIRY_LEDGERS) {
            return Err(RequestError::ExpiryTooFar);
        }
        let outputs: [OutputWitness; SPEND_OUTPUTS as usize] =
            outputs.try_into().map_err(|_| RequestError::MalformedCall)?;
        let commitments = [outputs[0].commitment(asset)?, outputs[1].commitment(asset)?];
        let public_asset = if withdrawal == 0 { PRIVATE_ASSET } else { asset };
        let root = self.tree().root();
        let call = into_call(Spend {
            proof: HexBytes(Vec::new()),
            root: Hex32(encode_digest(&root)),
            nullifiers: inputs.nullifiers.map(|digest| Hex32(encode_digest(&digest))),
            commitments: commitments.map(|digest| Hex32(encode_digest(&digest))),
            withdrawal: Amount(withdrawal),
            asset: public_asset,
            expiry_ledger: terms.expiry_ledger,
            relayer: terms.relayer.to_string(),
            fee: Amount(terms.fee),
        });
        let statement = Statement {
            root,
            nullifiers: inputs.nullifiers,
            commitments,
            withdrawal,
            asset: public_asset,
            binding: binding(self.context(), &call)?,
        };
        let witness = SpendWitness {
            asset,
            spend_key: spend_key.clone(),
            nullifier_key: SecretDigest::new(&self.viewing().nullifier_key()),
            inputs: inputs.witnesses,
            outputs,
        };
        Ok(UnprovenSpend {
            statement,
            witness,
            call,
        })
    }
}

impl OutputWitness {
    pub fn commitment(&self, asset: u32) -> Result<Digest, RequestError> {
        let inner = note::inner(&self.owner, &self.blinding.expose());
        commit(&inner, self.value, asset).ok_or(RequestError::InvalidAsset)
    }
}
