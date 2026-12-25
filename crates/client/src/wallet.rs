use core::fmt;
use std::collections::BTreeMap;

use api::encoding::Hex32;
use api::pool::{EventBody, PoolEvent};
use serde::{Deserialize, Serialize};
use spec::hash::Digest;
use spec::note::{self, decode_digest, encode_digest};

use crate::address::{Address, decryption_key};
use crate::context::PoolContext;
use crate::envelope::{NotePlaintext, Opener};
use crate::history::{HistoryEntry, HistoryKind, decode_change_memo, recipient_prefix};
use crate::keys::{DEPOSIT_GAP_LIMIT, OutputLabel, ViewingKey};
use crate::note::{Encoded, NoteSource, Opening, OwnedNote, commit, nullify};
use crate::tree::Tree;

pub const SWAP_OUTPUT_INDEX: u8 = 2;
pub const SPEND_OUTPUTS: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncError {
    Gap { expected: u32, found: u32 },
    Length { expected: u32, found: u32 },
    LedgerOrder,
    NonCanonical { leaf: u32 },
    Commitment { leaf: u32 },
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
            Self::Root => formatter.write_str("rebuilt root differs from the root on chain"),
            Self::TreeFull => formatter.write_str("tree is full"),
        }
    }
}

impl std::error::Error for SyncError {}

#[derive(Debug, Clone, PartialEq, Eq)]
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub notes: Vec<(Hex32, u32)>,
    pub deposits: Vec<(u32, u32)>,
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
    deposit_inners: BTreeMap<Encoded, u32>,
    next_deposit: u32,
    history: Vec<HistoryEntry>,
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
        EventBody::Transfer { .. } | EventBody::Withdraw { .. } => None,
    };
    if let Some((inner, value, asset, commitment)) = opened
        && commit(&inner, value, asset) != Some(commitment)
    {
        return Err(SyncError::Commitment { leaf });
    }
    Ok(commitments)
}

impl Wallet {
    pub fn new(context: PoolContext, viewing: ViewingKey) -> Self {
        let mut wallet = Self {
            address: Address::derive(&viewing),
            opener: Opener::new(&context, decryption_key(&viewing)),
            context,
            viewing,
            tree: Tree::new(),
            ledger: 0,
            notes: Vec::new(),
            by_nullifier: BTreeMap::new(),
            deposit_inners: BTreeMap::new(),
            next_deposit: 0,
            history: Vec::new(),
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

    pub fn reserve_notes(&mut self, nullifiers: &[Hex32], expiry_ledger: u32) {
        for nullifier in nullifiers {
            if self.by_nullifier.contains_key(&nullifier.0) && !self.is_pending(&nullifier.0) {
                self.pending.notes.push((*nullifier, expiry_ledger));
            }
        }
    }

    pub fn reserve_deposit(&mut self, counter: u32, expiry_ledger: u32) {
        self.pending.deposits.push((counter, expiry_ledger));
    }

    pub fn opens(&self, commitment: &Encoded, envelope: &[u8]) -> Option<NotePlaintext> {
        self.opener.open(commitment, envelope).ok()
    }

    pub fn is_pending(&self, nullifier: &Encoded) -> bool {
        self.pending.notes.iter().any(|(pending, _)| pending.0 == *nullifier)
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
            self.observe(event);
        }
        self.ledger = batch.ledger;
        self.prune_pending();
        Ok(())
    }

    fn prune_pending(&mut self) {
        let Self {
            pending,
            notes,
            by_nullifier,
            ledger,
            next_deposit,
            ..
        } = self;
        pending.notes.retain(|(nullifier, expiry)| {
            *expiry >= *ledger
                && by_nullifier
                    .get(&nullifier.0)
                    .is_none_or(|index| notes[*index].spent_ledger.is_none())
        });
        pending
            .deposits
            .retain(|(counter, expiry)| *expiry >= *ledger && *counter >= *next_deposit);
    }

    fn watch_deposits(&mut self, first: u32) {
        let owner = self.viewing.owner();
        for counter in first..self.next_deposit.saturating_add(DEPOSIT_GAP_LIMIT) {
            let blinding = self.viewing.deposit_blinding(counter);
            let inner = encode_digest(&note::inner(&owner, &blinding.expose()));
            self.deposit_inners.insert(inner, counter);
        }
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
                let Some(spent) = self.mark_spent(event, nullifiers) else {
                    return;
                };
                let kind = HistoryKind::Swapped {
                    asset_in: *asset_in,
                    asset_out: *asset_out,
                    withdrawal: withdrawal.0,
                    fee: fee.0,
                    got: got.0,
                };
                let first = &nullifiers[0];
                let change = &commitments[..usize::from(SPEND_OUTPUTS)];
                let mut resolved = self.recover_change(event, OutputLabel::Swap, first, change, spent, withdrawal.0);
                let opening = Opening {
                    asset: *asset_out,
                    value: got.0,
                    blinding: self
                        .viewing
                        .output_blinding(OutputLabel::Swap, &first.0, SWAP_OUTPUT_INDEX),
                };
                let inner = note::inner(self.address.owner(), &opening.blinding.expose());
                if encode_digest(&inner) == inner_out.0 {
                    self.receive(event, u32::from(SWAP_OUTPUT_INDEX), opening, NoteSource::Swap);
                } else {
                    resolved = false;
                }
                self.record_spend(event, spent, resolved.then_some(kind));
            }
        }
    }

    fn observe_deposit(&mut self, event: &PoolEvent, asset: u32, amount: u64, inner: &Hex32) {
        let Some(counter) = self.deposit_inners.get(&inner.0).copied() else {
            return;
        };
        let opening = Opening {
            asset,
            value: amount,
            blinding: self.viewing.deposit_blinding(counter),
        };
        if self.receive(event, 0, opening, NoteSource::Deposit) {
            self.record(event, HistoryKind::Deposited { asset, amount });
        }
        if counter >= self.next_deposit {
            let watched = self.next_deposit + DEPOSIT_GAP_LIMIT;
            self.next_deposit = counter + 1;
            self.watch_deposits(watched);
        }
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
