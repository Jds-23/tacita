use core::fmt;
use std::collections::BTreeMap;

use api::pool::PoolEvent;
use client::tree::Tree;
use services::chain::{CHUNK_LEAVES, TreeState, read_leaves, read_tree};
use services::event::{EventError, decode_event, event_leaves};
use services::rpc::{EVENTS_PER_PAGE, EventPage, INVALID_REQUEST, LEDGERS_PER_SCAN, Rpc, RpcError};
use services::xdr::ScAddress;
use spec::hash::Digest;
use spec::note::encode_digest;

use crate::store::{Contents, Store, StoreError};

const MAXIMUM_PAGES: usize = 10_000;

#[derive(Debug)]
pub enum SyncError {
    Rpc(RpcError),
    Store(StoreError),
    Event(EventError),
    MissingEvent { expected: usize, found: u32 },
    ConflictingEvent { first_leaf: u32 },
    Behind,
    RootMismatch { first_difference: Option<usize> },
}

impl fmt::Display for SyncError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rpc(error) => error.fmt(formatter),
            Self::Store(error) => error.fmt(formatter),
            Self::Event(error) => error.fmt(formatter),
            Self::MissingEvent { expected, found } => {
                write!(formatter, "missing event at leaf {expected}, next event is at {found}")
            }
            Self::ConflictingEvent { first_leaf } => write!(formatter, "event at leaf {first_leaf} conflicts"),
            Self::Behind => formatter.write_str("RPC has not indexed the ledger yet"),
            Self::RootMismatch {
                first_difference: Some(leaf),
            } => write!(formatter, "root differs from the chain, first at leaf {leaf}"),
            Self::RootMismatch { first_difference: None } => formatter.write_str("root differs from the chain"),
        }
    }
}

impl std::error::Error for SyncError {}

impl From<RpcError> for SyncError {
    fn from(error: RpcError) -> Self {
        Self::Rpc(error)
    }
}

impl From<StoreError> for SyncError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<EventError> for SyncError {
    fn from(error: EventError) -> Self {
        Self::Event(error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub state: TreeState,
    pub events: usize,
    pub backfilled: usize,
    pub lost: usize,
}

pub struct Source {
    pub rpc: Rpc,
    pub pool: ScAddress,
    pub pool_text: String,
}

pub struct Indexer {
    source: Source,
    store: Store,
    tree: Tree,
    ledger: u32,
}

impl Source {
    async fn scan(&self, first: u32, last: u32) -> Result<BTreeMap<u32, PoolEvent>, SyncError> {
        let mut events = BTreeMap::new();
        let mut start = first;
        while start <= last {
            let end = last.min(start.saturating_add(LEDGERS_PER_SCAN - 1));
            self.scan_window(start, end, &mut events).await?;
            start = end + 1;
        }
        Ok(events)
    }

    async fn scan_window(&self, first: u32, last: u32, events: &mut BTreeMap<u32, PoolEvent>) -> Result<(), SyncError> {
        let mut page = self.rpc.events_between(&self.pool_text, first, last).await?;
        for _ in 0..MAXIMUM_PAGES {
            if self.collect(&page, last, events)? {
                return Ok(());
            }
            let cursor = page.cursor.as_deref().ok_or(RpcError::Malformed)?;
            page = self.rpc.events_after(&self.pool_text, cursor).await?;
        }
        Err(RpcError::Malformed.into())
    }

    fn collect(&self, page: &EventPage, last: u32, events: &mut BTreeMap<u32, PoolEvent>) -> Result<bool, SyncError> {
        if page.latest_ledger < last {
            return Err(SyncError::Behind);
        }
        for record in &page.events {
            if record.ledger > last {
                return Ok(true);
            }
            if record.contract_id != self.pool_text {
                return Err(EventError::Malformed.into());
            }
            let Some(event) = decode_event(record)? else {
                continue;
            };
            let first_leaf = event.first_leaf;
            if events.get(&first_leaf).is_some_and(|known| *known != event) {
                return Err(SyncError::ConflictingEvent { first_leaf });
            }
            events.insert(first_leaf, event);
        }
        Ok(page.events.len() < EVENTS_PER_PAGE)
    }

    async fn first_difference(&self, tree: &Tree) -> Result<Option<usize>, SyncError> {
        let chain = read_leaves(&self.rpc, &self.pool, 0).await?;
        Ok((0..tree.len()).find(|position| tree.leaf(*position) != chain.leaves.get(*position)))
    }
}

impl Indexer {
    pub fn new(source: Source, store: Store, contents: Contents) -> Result<Self, StoreError> {
        let mut tree = Tree::new();
        if !contents.leaves.is_empty() {
            tree.append(&contents.leaves).map_err(|_| StoreError::Corrupted)?;
        }
        Ok(Self {
            source,
            store,
            tree,
            ledger: contents.ledger,
        })
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    pub async fn advance(&mut self) -> Result<Progress, SyncError> {
        let state = read_tree(&self.source.rpc, &self.source.pool).await?;
        if state.ledger < self.ledger {
            return Err(SyncError::Behind);
        }
        if state.next_index as usize == self.tree.len() {
            self.verify(&state, self.tree.len()).await?;
            self.save(state.ledger, self.tree.len(), &[])?;
            return Ok(Progress {
                state,
                events: 0,
                backfilled: 0,
                lost: 0,
            });
        }
        match self.source.scan(self.ledger + 1, state.ledger).await {
            Ok(scan) => self.append_events(state, scan).await,
            Err(SyncError::Rpc(RpcError::Remote(INVALID_REQUEST))) => self.recover().await,
            Err(error) => Err(error),
        }
    }

    async fn append_events(&mut self, state: TreeState, scan: BTreeMap<u32, PoolEvent>) -> Result<Progress, SyncError> {
        let start = self.tree.len();
        let mut leaves = Vec::new();
        let mut events = Vec::with_capacity(scan.len());
        for (first_leaf, event) in scan {
            let expected = start + leaves.len();
            if first_leaf as usize != expected {
                return Err(SyncError::MissingEvent {
                    expected,
                    found: first_leaf,
                });
            }
            leaves.extend(event_leaves(&event)?);
            events.push(event);
        }
        self.extend(&state, &leaves).await?;
        self.save(state.ledger, start, &events)?;
        Ok(Progress {
            state,
            events: events.len(),
            backfilled: 0,
            lost: 0,
        })
    }

    async fn recover(&mut self) -> Result<Progress, SyncError> {
        let health = self.source.rpc.health().await?;
        if self.ledger + 1 >= health.oldest_ledger {
            return Err(SyncError::Behind);
        }
        let start = self.tree.len();
        let first_chunk = start as u32 / CHUNK_LEAVES;
        let range = read_leaves(&self.source.rpc, &self.source.pool, first_chunk).await?;
        let state = range.tree;
        let known = start - (first_chunk * CHUNK_LEAVES) as usize;
        let missing = range.leaves.get(known..).ok_or(SyncError::Behind)?;
        let scan = self.source.scan(health.oldest_ledger, state.ledger).await?;
        let mut events = Vec::new();
        let mut covered = 0;
        for (first_leaf, event) in scan {
            let leaves = event_leaves(&event)?;
            let Some(offset) = (first_leaf as usize).checked_sub(start) else {
                continue;
            };
            if missing.get(offset..offset + leaves.len()) != Some(leaves.as_slice()) {
                return Err(SyncError::ConflictingEvent { first_leaf });
            }
            covered += leaves.len();
            events.push(event);
        }
        self.extend(&state, missing).await?;
        self.save(state.ledger, start, &events)?;
        Ok(Progress {
            state,
            events: events.len(),
            backfilled: missing.len(),
            lost: missing.len() - covered,
        })
    }

    async fn extend(&mut self, state: &TreeState, leaves: &[Digest]) -> Result<(), SyncError> {
        let start = self.tree.len();
        if !leaves.is_empty() {
            self.tree.append(leaves).map_err(|_| SyncError::Behind)?;
        }
        let verified = self.verify(state, start + leaves.len()).await;
        if verified.is_err() {
            self.tree.truncate(start);
        }
        verified
    }

    async fn verify(&mut self, state: &TreeState, length: usize) -> Result<(), SyncError> {
        if state.next_index as usize == length && encode_digest(&self.tree.root()) == state.root {
            return Ok(());
        }
        let first_difference = self.source.first_difference(&self.tree).await?;
        Err(SyncError::RootMismatch { first_difference })
    }

    fn save(&mut self, ledger: u32, start: usize, events: &[PoolEvent]) -> Result<(), SyncError> {
        let leaves: Vec<Digest> = (start..self.tree.len())
            .map_while(|position| self.tree.leaf(position).copied())
            .collect();
        if ledger != self.ledger || !leaves.is_empty() {
            let saved = self.store.commit(ledger, start as u32, &leaves, events);
            if let Err(error) = saved {
                self.tree.truncate(start);
                return Err(error.into());
            }
            self.ledger = ledger;
        }
        Ok(())
    }
}
