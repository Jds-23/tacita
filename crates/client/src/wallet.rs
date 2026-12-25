use core::fmt;
use std::collections::BTreeMap;

use api::encoding::Hex32;
use api::pool::{EventBody, PoolEvent, SpendCall};
use serde::{Deserialize, Serialize};
use spec::hash::Digest;
use spec::note::{self, decode_digest, encode_digest};

use crate::address::{Address, decryption_key};
use crate::context::{PoolContext, StellarAddress};
use crate::envelope::{MEMO_BYTES, NotePlaintext, Opener};
use crate::history::{HistoryEntry, HistoryKind, decode_change_memo, recipient_prefix};
use crate::keys::{DEPOSIT_GAP_LIMIT, OutputLabel, ViewingKey};
use crate::note::{Encoded, NoteSource, Opening, OwnedNote, commit, nullify};
use crate::pending::{Hold, Landing, MAXIMUM_EXPIRY_LEDGERS, Pending, PendingSpend, SpendStatus};
use crate::request::RequestError;
use crate::secret::SecretDigest;
use crate::tree::Tree;

pub const SPEND_OUTPUTS: u8 = 2;
pub const SWAP_OUTPUT_FIRST: u8 = SPEND_OUTPUTS;
pub const SWAP_OUTPUT_ATTEMPTS: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncError {
    Gap { expected: u32, found: u32 },
    Length { expected: u32, found: u32 },
    LedgerOrder,
    NonCanonical { leaf: u32 },
    Commitment { leaf: u32 },
    Recipient { leaf: u32 },
    Root,
    TreeFull,
}

impl fmt::Display for SyncError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gap { expected, found } => write!(formatter, "expected leaf {expected}, event starts at {found}"),
            Self::Length { expected, found } => write!(formatter, "chain has {expected} leaves, events give {found}"),
            Self::LedgerOrder => formatter.write_str("events are not in ledger order"),
            Self::NonCanonical { leaf } => write!(formatter, "event at leaf {leaf} has a non-canonical digest"),
            Self::Commitment { leaf } => write!(formatter, "event at leaf {leaf} does not match its commitment"),
            Self::Recipient { leaf } => write!(formatter, "event at leaf {leaf} has a malformed recipient"),
            Self::Root => formatter.write_str("rebuilt root differs from the root on chain"),
            Self::TreeFull => formatter.write_str("tree is full"),
        }
    }
}

impl std::error::Error for SyncError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Batch {
    pub events: Vec<PoolEvent>,
    pub next_index: u32,
    pub root: Hex32,
    pub ledger: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Balance {
    pub asset: u32,
    pub available: u128,
    pub pending: u128,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WatchedInner {
    origin: InnerOrigin,
    is_seen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InnerOrigin {
    Deposit { counter: u32 },
    Swap { first_nullifier: Encoded, output_index: u8 },
}

pub struct Wallet {
    context: PoolContext,
    viewing: ViewingKey,
    address: Address,
    opener: Opener,
    tree: Tree,
    ledger: u32,
    notes: Vec<OwnedNote>,
    by_nullifier: BTreeMap<Encoded, usize>,
    watched_inners: BTreeMap<Encoded, WatchedInner>,
    public_notes: BTreeMap<u32, u64>,
    next_deposit: u32,
    history: Vec<HistoryEntry>,
    landings: BTreeMap<Encoded, Landing>,
    pending: Pending,
}

fn check_event(event: &PoolEvent) -> Result<Vec<Digest>, SyncError> {
    let leaf = event.first_leaf;
    let decode = |value: &Hex32| decode_digest(&value.0).map_err(|_| SyncError::NonCanonical { leaf });
    let commitments = event
        .body
        .commitments()
        .iter()
        .map(decode)
        .collect::<Result<Vec<_>, _>>()?;
    let opened = match &event.body {
        EventBody::Deposit {
            asset, amount, inner, ..
        } => Some((decode(inner)?, amount.0, *asset, commitments[0])),
        EventBody::Swap {
            inner_out,
            got,
            asset_out,
            ..
        } => Some((decode(inner_out)?, got.0, *asset_out, commitments[2])),
        EventBody::Withdraw { recipient, .. } => {
            StellarAddress::parse(recipient).map_err(|_| SyncError::Recipient { leaf })?;
            None
        }
        EventBody::Transfer { .. } => None,
    };
    if let Some((inner, value, asset, commitment)) = opened
        && commit(&inner, value, asset) != Some(commitment)
    {
        return Err(SyncError::Commitment { leaf });
    }
    Ok(commitments)
}

fn unsolicited(asset: u32, amount: u64) -> HistoryKind {
    HistoryKind::Received {
        asset,
        amount,
        memo: [0; MEMO_BYTES],
    }
}

impl Wallet {
    pub fn new(context: PoolContext, viewing: ViewingKey) -> Self {
        let mut wallet = Self {
            address: Address::derive(&viewing, &context),
            opener: Opener::new(&context, decryption_key(&viewing)),
            context,
            viewing,
            tree: Tree::new(),
            ledger: 0,
            notes: Vec::new(),
            by_nullifier: BTreeMap::new(),
            watched_inners: BTreeMap::new(),
            public_notes: BTreeMap::new(),
            next_deposit: 0,
            history: Vec::new(),
            landings: BTreeMap::new(),
            pending: Pending::default(),
        };
        wallet.watch_deposits(0);
        wallet
    }

    pub fn context(&self) -> &PoolContext {
        &self.context
    }

    pub fn viewing(&self) -> &ViewingKey {
        &self.viewing
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    pub fn ledger(&self) -> u32 {
        self.ledger
    }

    pub fn notes(&self) -> &[OwnedNote] {
        &self.notes
    }

    pub fn history(&self) -> &[HistoryEntry] {
        &self.history
    }

    pub fn anonymity_upper_bound(&self, asset: u32) -> u64 {
        self.public_notes.get(&asset).copied().unwrap_or(0)
    }

    pub fn next_deposit(&self) -> u32 {
        self.next_deposit
    }

    pub fn next_index(&self) -> u32 {
        let length = u32::try_from(self.tree.len());
        assert!(length.is_ok());
        length.unwrap_or(u32::MAX)
    }

    pub fn pending(&self) -> &Pending {
        &self.pending
    }

    pub fn restore_pending(&mut self, pending: Pending) {
        self.pending = pending;
        self.prune_pending();
    }

    pub fn restarted(&self) -> Self {
        let mut wallet = Self::new(self.context, self.viewing.clone());
        wallet.pending = self.pending.clone();
        wallet
    }

    pub fn mark_restored(&mut self) {
        self.pending.hold = Hold::Undated;
    }

    fn is_unspent(&self, nullifier: &Encoded) -> bool {
        self.by_nullifier
            .get(nullifier)
            .is_some_and(|index| self.notes[*index].spent_ledger.is_none())
    }

    pub fn reserve_spend(&mut self, call: &SpendCall) -> Result<PendingSpend, RequestError> {
        let spend = call.spend();
        if spend.expiry_ledger < self.ledger {
            return Err(RequestError::Expired);
        }
        let mut conflicts = self
            .pending
            .spends
            .iter()
            .filter(|pending| spend.nullifiers.iter().any(|nullifier| pending.spends(nullifier)))
            .map(|pending| pending.id);
        let id = match conflicts.next() {
            Some(id) if spend.nullifiers.contains(&id) && conflicts.all(|other| other == id) => id,
            Some(_) => return Err(RequestError::NotesReserved),
            None => *spend
                .nullifiers
                .iter()
                .find(|nullifier| self.is_unspent(&nullifier.0))
                .ok_or(RequestError::UnknownNotes)?,
        };
        let reserved = PendingSpend {
            id,
            nullifiers: spend.nullifiers,
            commitments: spend.commitments,
            expiry_ledger: spend.expiry_ledger,
        };
        if !self.pending.spends.contains(&reserved) {
            self.pending.spends.push(reserved);
        }
        let first = spend.nullifiers[0];
        if self.by_nullifier.contains_key(&first.0) && !self.was_first(&first.0) {
            self.pending.used_first.push(first);
        }
        Ok(reserved)
    }

    pub fn discard_unsent(&mut self, spend: &PendingSpend) {
        self.pending.spends.retain(|pending| pending != spend);
    }

    fn landing(&self, spend: &PendingSpend) -> Option<&Landing> {
        self.landings
            .get(&spend.commitments[0].0)
            .filter(|landing| landing.commitments == spend.commitments)
    }

    pub fn unresolved(&self) -> impl Iterator<Item = &PendingSpend> {
        self.pending.spends.iter().filter(|spend| self.landing(spend).is_none())
    }

    pub fn status(&self, spend: &PendingSpend) -> SpendStatus {
        if let Some(landing) = self.landing(spend) {
            return if landing.nullifiers == spend.nullifiers {
                SpendStatus::Confirmed(*landing)
            } else {
                SpendStatus::Contradicted(*landing)
            };
        }
        let latest_open = self
            .unresolved()
            .filter(|open| open.id == spend.id)
            .map(|open| open.expiry_ledger)
            .max();
        if let Some(expiry_ledger) = latest_open {
            SpendStatus::Unresolved { expiry_ledger }
        } else if !self.is_unspent(&spend.id.0) {
            SpendStatus::Replaced
        } else if spend.expiry_ledger < self.ledger {
            SpendStatus::Expired
        } else {
            SpendStatus::Unresolved {
                expiry_ledger: spend.expiry_ledger,
            }
        }
    }

    pub fn settlement(&self, attempts: &[PendingSpend]) -> Option<SpendStatus> {
        let statuses = || attempts.iter().map(|attempt| self.status(attempt));
        statuses()
            .find(|status| matches!(status, SpendStatus::Confirmed(_)))
            .or_else(|| statuses().find(|status| matches!(status, SpendStatus::Contradicted(_))))
            .or_else(|| statuses().last())
    }

    pub(crate) fn was_first(&self, nullifier: &Encoded) -> bool {
        self.pending.used_first.iter().any(|used| used.0 == *nullifier)
    }

    pub fn reserve_deposit(&mut self, counter: u32, expiry_ledger: u32) {
        self.pending.deposits.push((counter, expiry_ledger));
    }

    pub fn opens(&self, commitment: &Encoded, envelope: &[u8]) -> Option<NotePlaintext> {
        self.opener.open(commitment, envelope).ok()
    }

    pub fn is_pending(&self, nullifier: &Encoded) -> bool {
        self.pending
            .spends
            .iter()
            .any(|pending| pending.spends(&Hex32(*nullifier)))
    }

    pub fn balances(&self) -> Vec<Balance> {
        let mut balances: BTreeMap<u32, Balance> = BTreeMap::new();
        for note in self.notes.iter().filter(|note| note.spent_ledger.is_none()) {
            let balance = balances.entry(note.asset).or_insert(Balance {
                asset: note.asset,
                available: 0,
                pending: 0,
            });
            if self.is_pending(&note.nullifier) {
                balance.pending += u128::from(note.value);
            } else {
                balance.available += u128::from(note.value);
            }
        }
        balances.into_values().collect()
    }

    pub fn apply(&mut self, batch: &Batch) -> Result<(), SyncError> {
        let start = self.next_index();
        let mut expected = start;
        let mut ledger = self.ledger;
        let mut leaves = Vec::new();
        for event in &batch.events {
            if event.first_leaf != expected {
                return Err(SyncError::Gap {
                    expected,
                    found: event.first_leaf,
                });
            }
            if event.ledger < ledger || event.ledger > batch.ledger {
                return Err(SyncError::LedgerOrder);
            }
            ledger = event.ledger;
            let commitments = check_event(event)?;
            let count = u32::try_from(commitments.len()).map_err(|_| SyncError::TreeFull)?;
            expected = expected.checked_add(count).ok_or(SyncError::TreeFull)?;
            leaves.extend(commitments);
        }
        if batch.ledger < ledger {
            return Err(SyncError::LedgerOrder);
        }
        if expected != batch.next_index {
            return Err(SyncError::Length {
                expected: batch.next_index,
                found: expected,
            });
        }
        let length = self.tree.len();
        self.tree.append(&leaves).map_err(|_| SyncError::TreeFull)?;
        if encode_digest(&self.tree.root()) != batch.root.0 {
            self.tree.truncate(length);
            return Err(SyncError::Root);
        }
        for event in &batch.events {
            self.record_landing(event);
            self.observe(event);
        }
        self.ledger = batch.ledger;
        self.date_hold();
        self.prune_pending();
        Ok(())
    }

    fn record_landing(&mut self, event: &PoolEvent) {
        if let Some((nullifiers, commitments)) = event.body.spend() {
            let landing = Landing {
                nullifiers: *nullifiers,
                commitments,
                ledger: event.ledger,
                transaction: event.transaction,
                first_leaf: event.first_leaf,
            };
            self.landings.insert(commitments[0].0, landing);
        }
    }

    fn date_hold(&mut self) {
        self.pending.hold = match self.pending.hold {
            Hold::Undated => Hold::Until {
                ledger: self.ledger.saturating_add(MAXIMUM_EXPIRY_LEDGERS),
            },
            Hold::Until { ledger } if ledger < self.ledger => Hold::Clear,
            hold => hold,
        };
    }

    fn prune_pending(&mut self) {
        let landed: Vec<(PendingSpend, Landing)> = self
            .pending
            .spends
            .iter()
            .filter_map(|spend| Some((*spend, *self.landing(spend)?)))
            .collect();
        for (spend, landing) in &landed {
            for nullifier in &spend.nullifiers {
                if let Some(index) = self.by_nullifier.get(&nullifier.0) {
                    self.notes[*index].spent_ledger.get_or_insert(landing.ledger);
                }
            }
        }
        let Self {
            pending,
            notes,
            by_nullifier,
            ledger,
            next_deposit,
            ..
        } = self;
        pending.spends.retain(
            |spend| match landed.iter().find(|(settled, _)| settled.id == spend.id) {
                Some((settled, landing)) => settled == spend && landing.nullifiers != spend.nullifiers,
                None => spend.expiry_ledger >= *ledger,
            },
        );
        pending.used_first.retain(|nullifier| {
            by_nullifier
                .get(&nullifier.0)
                .is_none_or(|index| notes[*index].spent_ledger.is_none())
        });
        pending
            .deposits
            .retain(|(counter, expiry)| *expiry >= *ledger && *counter >= *next_deposit);
    }

    fn watch(&mut self, blinding: &SecretDigest, origin: InnerOrigin) {
        let inner = note::inner(self.address.owner(), &blinding.expose());
        let watched = WatchedInner { origin, is_seen: false };
        self.watched_inners.entry(encode_digest(&inner)).or_insert(watched);
    }

    fn watch_deposits(&mut self, first: u32) {
        for counter in first..self.next_deposit.saturating_add(DEPOSIT_GAP_LIMIT) {
            let blinding = self.viewing.deposit_blinding(counter);
            self.watch(&blinding, InnerOrigin::Deposit { counter });
        }
    }

    fn watch_swaps(&mut self, first_nullifier: Encoded) {
        for output_index in SWAP_OUTPUT_FIRST..SWAP_OUTPUT_FIRST + SWAP_OUTPUT_ATTEMPTS {
            let origin = InnerOrigin::Swap {
                first_nullifier,
                output_index,
            };
            self.watch(&self.blinding_of(&origin), origin);
        }
    }

    fn blinding_of(&self, origin: &InnerOrigin) -> SecretDigest {
        match origin {
            InnerOrigin::Deposit { counter } => self.viewing.deposit_blinding(*counter),
            InnerOrigin::Swap {
                first_nullifier,
                output_index,
            } => self
                .viewing
                .output_blinding(OutputLabel::Swap, first_nullifier, *output_index),
        }
    }

    pub(crate) fn unused_swap_inner(&self, first_nullifier: &Encoded) -> Option<Encoded> {
        (SWAP_OUTPUT_FIRST..SWAP_OUTPUT_FIRST + SWAP_OUTPUT_ATTEMPTS)
            .map(|index| {
                let blinding = self.viewing.output_blinding(OutputLabel::Swap, first_nullifier, index);
                encode_digest(&note::inner(self.address.owner(), &blinding.expose()))
            })
            .find(|inner| self.watched_inners.get(inner).is_none_or(|watched| !watched.is_seen))
    }

    fn receive_inner(
        &mut self,
        event: &PoolEvent,
        offset: u32,
        (inner, asset, value): (&Hex32, u32, u64),
        source: NoteSource,
    ) -> Option<InnerOrigin> {
        *self.public_notes.entry(asset).or_default() += 1;
        let watched = self.watched_inners.get_mut(&inner.0)?;
        watched.is_seen = true;
        let origin = watched.origin;
        let opening = Opening {
            asset,
            value,
            blinding: self.blinding_of(&origin),
        };
        let is_received = self.receive(event, offset, opening, source);
        if let InnerOrigin::Deposit { counter } = origin
            && counter >= self.next_deposit
        {
            let first_unwatched = self.next_deposit + DEPOSIT_GAP_LIMIT;
            self.next_deposit = counter + 1;
            self.watch_deposits(first_unwatched);
        }
        is_received.then_some(origin)
    }

    fn observe(&mut self, event: &PoolEvent) {
        match &event.body {
            EventBody::Deposit {
                asset, amount, inner, ..
            } => self.observe_deposit(event, *asset, amount.0, inner),
            EventBody::Transfer {
                nullifiers,
                commitments,
                envelopes,
            } => {
                let opened: Vec<_> = envelopes
                    .iter()
                    .zip(commitments)
                    .map(|(envelope, commitment)| self.opens(&commitment.0, &envelope.0))
                    .collect();
                let spent = self.mark_spent(event, nullifiers);
                self.observe_transfer(event, nullifiers, opened, spent);
            }
            EventBody::Withdraw {
                nullifiers,
                commitments,
                withdrawal,
                asset,
                fee,
                recipient,
            } => {
                let Some(spent) = self.mark_spent(event, nullifiers) else {
                    return;
                };
                let kind = HistoryKind::Withdrawn {
                    asset: *asset,
                    withdrawal: withdrawal.0,
                    fee: fee.0,
                    recipient: recipient.clone(),
                };
                let resolved = self.recover_change(
                    event,
                    OutputLabel::Withdraw,
                    &nullifiers[0],
                    commitments,
                    spent,
                    withdrawal.0,
                );
                self.record_spend(event, spent, resolved.then_some(kind));
            }
            EventBody::Swap {
                nullifiers,
                commitments,
                asset_in,
                asset_out,
                withdrawal,
                fee,
                got,
                inner_out,
            } => {
                let is_ours = nullifiers
                    .iter()
                    .any(|nullifier| self.by_nullifier.contains_key(&nullifier.0));
                if is_ours {
                    self.watch_swaps(nullifiers[0].0);
                }
                let received = self.receive_inner(
                    event,
                    u32::from(SPEND_OUTPUTS),
                    (inner_out, *asset_out, got.0),
                    NoteSource::Swap,
                );
                let Some(spent) = self.mark_spent(event, nullifiers) else {
                    if received.is_some() {
                        self.record(event, unsolicited(*asset_out, got.0));
                    }
                    return;
                };
                let kind = HistoryKind::Swapped {
                    asset_in: *asset_in,
                    asset_out: *asset_out,
                    withdrawal: withdrawal.0,
                    fee: fee.0,
                    got: got.0,
                };
                let change = &commitments[..usize::from(SPEND_OUTPUTS)];
                let has_change =
                    self.recover_change(event, OutputLabel::Swap, &nullifiers[0], change, spent, withdrawal.0);
                let resolved = has_change && received.is_some();
                self.record_spend(event, spent, resolved.then_some(kind));
            }
        }
    }

    fn observe_deposit(&mut self, event: &PoolEvent, asset: u32, amount: u64, inner: &Hex32) {
        let kind = match self.receive_inner(event, 0, (inner, asset, amount), NoteSource::Deposit) {
            Some(InnerOrigin::Deposit { .. }) => HistoryKind::Deposited { asset, amount },
            Some(InnerOrigin::Swap { .. }) => unsolicited(asset, amount),
            None => return,
        };
        self.record(event, kind);
    }

    fn observe_transfer(
        &mut self,
        event: &PoolEvent,
        nullifiers: &[Hex32; 2],
        opened: Vec<Option<NotePlaintext>>,
        spent: Option<(u32, u128)>,
    ) {
        let own_prefix = recipient_prefix(self.address.id());
        let mut kind = None;
        for (index, plaintext) in (0u8..).zip(opened) {
            let Some(plaintext) = plaintext else { continue };
            let opening = Opening {
                asset: plaintext.asset,
                value: plaintext.value,
                blinding: plaintext.blinding,
            };
            if !self.matches(event, u32::from(index), &opening) {
                continue;
            }
            let (asset, value) = (opening.asset, opening.value);
            let Some((spent_asset, total)) = spent else {
                if self.receive(event, u32::from(index), opening, NoteSource::Received) {
                    let memo = plaintext.memo;
                    self.record(
                        event,
                        HistoryKind::Received {
                            asset,
                            amount: value,
                            memo,
                        },
                    );
                }
                continue;
            };
            let derived = self
                .viewing
                .output_blinding(OutputLabel::Transfer, &nullifiers[0].0, index);
            if derived == opening.blinding {
                let (recipient, amount) = decode_change_memo(&plaintext.memo);
                if asset == spent_asset && u128::from(value) + u128::from(amount) == total {
                    kind = Some(if recipient == own_prefix {
                        HistoryKind::Consolidated { asset, amount }
                    } else {
                        HistoryKind::Sent {
                            asset,
                            amount,
                            recipient,
                        }
                    });
                }
            }
            self.receive(event, u32::from(index), opening, NoteSource::Change);
        }
        if let Some(spent) = spent {
            self.record_spend(event, spent, kind);
        }
    }

    fn mark_spent(&mut self, event: &PoolEvent, nullifiers: &[Hex32; 2]) -> Option<(u32, u128)> {
        let mut spent: Option<(u32, u128)> = None;
        for nullifier in nullifiers {
            let Some(index) = self.by_nullifier.get(&nullifier.0) else {
                continue;
            };
            let note = &mut self.notes[*index];
            if note.spent_ledger.is_some() {
                continue;
            }
            note.spent_ledger = Some(event.ledger);
            let total = spent.map_or(0, |(_, total)| total) + u128::from(note.value);
            spent = Some((note.asset, total));
        }
        spent
    }

    fn recover_change(
        &mut self,
        event: &PoolEvent,
        label: OutputLabel,
        first_nullifier: &Hex32,
        commitments: &[Hex32],
        spent: (u32, u128),
        withdrawal: u64,
    ) -> bool {
        let (asset, total) = spent;
        let Some(change) = total
            .checked_sub(u128::from(withdrawal))
            .and_then(|change| u64::try_from(change).ok())
        else {
            return false;
        };
        for (index, _) in (0..SPEND_OUTPUTS).zip(commitments) {
            let opening = Opening {
                asset,
                value: change,
                blinding: self.viewing.output_blinding(label, &first_nullifier.0, index),
            };
            if self.matches(event, u32::from(index), &opening) {
                self.receive(event, u32::from(index), opening, NoteSource::Change);
                return true;
            }
        }
        false
    }

    fn matches(&self, event: &PoolEvent, offset: u32, opening: &Opening) -> bool {
        let leaf = event.body.commitments().get(offset as usize);
        opening
            .commitment(self.address.owner())
            .is_some_and(|commitment| leaf.is_some_and(|leaf| leaf.0 == encode_digest(&commitment)))
    }

    fn receive(&mut self, event: &PoolEvent, offset: u32, opening: Opening, source: NoteSource) -> bool {
        let Some(commitment) = opening.commitment(self.address.owner()) else {
            return false;
        };
        if opening.value == 0 || !self.matches(event, offset, &opening) {
            return false;
        }
        let nullifier = nullify(&self.viewing, &commitment);
        if self.by_nullifier.contains_key(&nullifier) {
            return false;
        }
        self.by_nullifier.insert(nullifier, self.notes.len());
        self.watch_swaps(nullifier);
        self.notes.push(OwnedNote {
            asset: opening.asset,
            value: opening.value,
            leaf_index: event.first_leaf + offset,
            commitment: encode_digest(&commitment),
            nullifier,
            blinding: opening.blinding,
            source,
            created_ledger: event.ledger,
            spent_ledger: None,
        });
        true
    }

    fn record_spend(&mut self, event: &PoolEvent, spent: (u32, u128), kind: Option<HistoryKind>) {
        let unresolved = HistoryKind::Unresolved {
            asset: spent.0,
            spent: u64::try_from(spent.1).unwrap_or(u64::MAX),
        };
        self.record(event, kind.unwrap_or(unresolved));
    }

    fn record(&mut self, event: &PoolEvent, kind: HistoryKind) {
        self.history.push(HistoryEntry {
            ledger: event.ledger,
            transaction: event.transaction.0,
            first_leaf: event.first_leaf,
            kind,
        });
    }
}
