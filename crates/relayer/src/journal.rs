use core::fmt;
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Mutex;

use api::encoding::Hex32;
use rusqlite::{Connection, Row, params};

use crate::claims::{CallHash, Keys, REMEMBERED_CALLS};

const OWNER_ONLY: u32 = 0o600;
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS calls (number INTEGER PRIMARY KEY, call BLOB NOT NULL UNIQUE,
        first_nullifier BLOB NOT NULL, second_nullifier BLOB NOT NULL,
        first_commitment BLOB NOT NULL, second_commitment BLOB NOT NULL,
        hash BLOB NOT NULL, deadline INTEGER NOT NULL, state INTEGER NOT NULL) STRICT;
";
const SENDING: u8 = 0;
const SUBMITTED: u8 = 1;
const LANDED: u8 = 2;

#[derive(Debug)]
pub enum JournalError {
    File(std::io::Error),
    Database(rusqlite::Error),
    Locked,
}

impl fmt::Display for JournalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(error) => write!(formatter, "submission journal: {error}"),
            Self::Database(error) => write!(formatter, "submission journal: {error}"),
            Self::Locked => formatter.write_str("submission journal is unusable"),
        }
    }
}

impl std::error::Error for JournalError {}

impl From<std::io::Error> for JournalError {
    fn from(error: std::io::Error) -> Self {
        Self::File(error)
    }
}

impl From<rusqlite::Error> for JournalError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Sending,
    Submitted,
    Landed,
}

pub struct Record {
    pub call: CallHash,
    pub keys: Keys,
    pub transaction: Hex32,
    pub deadline: u64,
    pub stage: Stage,
}

pub struct Journal {
    connection: Mutex<Connection>,
}

fn decode(row: &Row<'_>) -> rusqlite::Result<Record> {
    Ok(Record {
        call: row.get(0)?,
        keys: Keys {
            nullifiers: [Hex32(row.get(1)?), Hex32(row.get(2)?)],
            commitments: [Hex32(row.get(3)?), Hex32(row.get(4)?)],
        },
        transaction: Hex32(row.get(5)?),
        deadline: row.get::<_, i64>(6)?.unsigned_abs(),
        stage: match row.get::<_, u8>(7)? {
            LANDED => Stage::Landed,
            SUBMITTED => Stage::Submitted,
            _ => Stage::Sending,
        },
    })
}

impl Journal {
    pub fn open(path: &Path) -> Result<Self, JournalError> {
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory)?;
        }
        OpenOptions::new()
            .append(true)
            .create(true)
            .mode(OWNER_ONLY)
            .open(path)?;
        let connection = Connection::open(path)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        connection.execute_batch(SCHEMA)?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    fn with<T>(&self, action: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, JournalError> {
        let connection = self.connection.lock().map_err(|_| JournalError::Locked)?;
        Ok(action(&connection)?)
    }

    pub fn load(&self) -> Result<Vec<Record>, JournalError> {
        self.with(|connection| {
            connection
                .prepare(
                    "SELECT call, first_nullifier, second_nullifier, first_commitment, second_commitment,
                        hash, deadline, state FROM calls ORDER BY number",
                )?
                .query_map([], decode)?
                .collect()
        })
    }

    pub fn start(&self, call: &CallHash, keys: &Keys, transaction: &Hex32, deadline: u64) -> Result<(), JournalError> {
        self.with(|connection| {
            connection.execute(
                "INSERT OR REPLACE INTO calls (call, first_nullifier, second_nullifier, first_commitment,
                    second_commitment, hash, deadline, state) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    call,
                    keys.nullifiers[0].0,
                    keys.nullifiers[1].0,
                    keys.commitments[0].0,
                    keys.commitments[1].0,
                    transaction.0,
                    i64::try_from(deadline).unwrap_or(i64::MAX),
                    SENDING
                ],
            )?;
            Ok(())
        })
    }

    fn set_state(&self, call: &CallHash, state: u8) -> Result<(), JournalError> {
        self.with(|connection| {
            connection.execute("UPDATE calls SET state = ?1 WHERE call = ?2", params![state, call])?;
            Ok(())
        })
    }

    pub fn submitted(&self, call: &CallHash) -> Result<(), JournalError> {
        self.set_state(call, SUBMITTED)
    }

    pub fn landed(&self, call: &CallHash) -> Result<(), JournalError> {
        self.set_state(call, LANDED)?;
        self.with(|connection| {
            connection.execute(
                "DELETE FROM calls WHERE state = ?1 AND number <= (SELECT MAX(number) FROM calls) - ?2",
                params![LANDED, REMEMBERED_CALLS],
            )?;
            Ok(())
        })
    }

    pub fn forget(&self, call: &CallHash) -> Result<(), JournalError> {
        self.with(|connection| {
            connection.execute("DELETE FROM calls WHERE call = ?1", params![call])?;
            Ok(())
        })
    }
}
