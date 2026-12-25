use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use api::ErrorCode;
use api::encoding::Hex32;
use api::pool::Spend;
use tokio::sync::watch;

pub const REMEMBERED_CALLS: u32 = 4096;

pub type Outcome = Result<Hex32, ErrorCode>;
pub type CallHash = [u8; 32];

#[derive(Debug, Default, Clone, Copy)]
pub struct Report {
    pub accepted: Option<Hex32>,
    pub outcome: Option<Outcome>,
}

struct Entry {
    call: CallHash,
    report: watch::Receiver<Report>,
}

impl Entry {
    fn conflict(&self) -> ErrorCode {
        match self.report.borrow().outcome {
            Some(Ok(_)) => ErrorCode::NullifierSpent,
            _ => ErrorCode::NullifierPending,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Keys {
    pub nullifiers: [Hex32; 2],
    pub commitments: [Hex32; 2],
}

#[derive(Default)]
struct Table {
    nullifiers: HashMap<Hex32, Arc<Entry>>,
    commitments: HashMap<Hex32, Arc<Entry>>,
    settled: VecDeque<Keys>,
}

#[derive(Default)]
pub struct Claims {
    table: Mutex<Table>,
}

pub enum Claim {
    New(watch::Sender<Report>),
    Known(watch::Receiver<Report>),
}

impl From<&Spend> for Keys {
    fn from(spend: &Spend) -> Self {
        Self {
            nullifiers: spend.nullifiers,
            commitments: spend.commitments,
        }
    }
}

impl Table {
    fn remove(&mut self, keys: &Keys) {
        for nullifier in &keys.nullifiers {
            self.nullifiers.remove(nullifier);
        }
        for commitment in &keys.commitments {
            self.commitments.remove(commitment);
        }
    }
}

impl Claims {
    pub fn claim(&self, keys: &Keys, call: CallHash) -> Result<Claim, ErrorCode> {
        let mut table = self.table.lock().map_err(|_| ErrorCode::Unavailable)?;
        let known = keys.nullifiers.iter().find_map(|key| table.nullifiers.get(key));
        if let Some(entry) = known {
            return if entry.call == call {
                Ok(Claim::Known(entry.report.clone()))
            } else {
                Err(entry.conflict())
            };
        }
        if keys.commitments.iter().any(|key| table.commitments.contains_key(key)) {
            return Err(ErrorCode::DuplicateCommitment);
        }
        let (sender, report) = watch::channel(Report::default());
        let entry = Arc::new(Entry { call, report });
        for nullifier in &keys.nullifiers {
            table.nullifiers.insert(*nullifier, Arc::clone(&entry));
        }
        for commitment in &keys.commitments {
            table.commitments.insert(*commitment, Arc::clone(&entry));
        }
        Ok(Claim::New(sender))
    }

    pub fn release(&self, keys: &Keys) {
        if let Ok(mut table) = self.table.lock() {
            table.remove(keys);
        }
    }

    pub fn settle(&self, keys: Keys) {
        if let Ok(mut table) = self.table.lock() {
            table.settled.push_back(keys);
            if table.settled.len() > REMEMBERED_CALLS as usize
                && let Some(oldest) = table.settled.pop_front()
            {
                table.remove(&oldest);
            }
        }
    }
}
