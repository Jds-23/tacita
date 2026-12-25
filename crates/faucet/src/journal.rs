use core::fmt;
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Mutex;

use api::encoding::Hex32;
use rusqlite::{Connection, OptionalExtension, Row, params};
use services::limits::DAY;
use services::transaction::now;

const OWNER_ONLY: u32 = 0o600;
const KEPT_DAYS: i64 = 30;
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS deposits (inner BLOB PRIMARY KEY, hash BLOB NOT NULL, deadline INTEGER NOT NULL,
        day INTEGER NOT NULL, state INTEGER NOT NULL) STRICT;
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
            Self::File(error) => write!(formatter, "deposit journal: {error}"),
            Self::Database(error) => write!(formatter, "deposit journal: {error}"),
            Self::Locked => formatter.write_str("deposit journal is unusable"),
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

pub struct Unfinished {
    pub inner: Hex32,
    pub transaction: Hex32,
    pub deadline: u64,
}

pub struct Journal {
    connection: Mutex<Connection>,
}

fn today() -> i64 {
    i64::try_from(now() / DAY.as_secs()).unwrap_or(i64::MAX)
}

fn decode(row: &Row<'_>) -> rusqlite::Result<Unfinished> {
    Ok(Unfinished {
        inner: Hex32(row.get(0)?),
        transaction: Hex32(row.get(1)?),
        deadline: row.get::<_, i64>(2)?.unsigned_abs(),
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
        connection.execute(
            "DELETE FROM deposits WHERE state = ?1 AND day < ?2",
            params![LANDED, today() - KEPT_DAYS],
        )?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    fn with<T>(&self, action: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, JournalError> {
        let connection = self.connection.lock().map_err(|_| JournalError::Locked)?;
        Ok(action(&connection)?)
    }

    pub fn paid(&self, inner: &Hex32) -> Result<Option<Hex32>, JournalError> {
        self.with(|connection| {
            connection
                .query_row(
                    "SELECT hash FROM deposits WHERE inner = ?1 AND state <> ?2",
                    params![inner.0, SENDING],
                    |row| row.get(0).map(Hex32),
                )
                .optional()
        })
    }

    pub fn today(&self) -> Result<u32, JournalError> {
        self.with(|connection| {
            connection.query_row("SELECT count(*) FROM deposits WHERE day = ?1", [today()], |row| {
                row.get(0)
            })
        })
    }

    pub fn unfinished(&self) -> Result<Vec<Unfinished>, JournalError> {
        self.with(|connection| {
            connection
                .prepare("SELECT inner, hash, deadline FROM deposits WHERE state <> ?1")?
                .query_map([LANDED], decode)?
                .collect()
        })
    }

    pub fn start(&self, inner: &Hex32, transaction: &Hex32, deadline: u64) -> Result<(), JournalError> {
        self.with(|connection| {
            connection.execute(
                "INSERT OR REPLACE INTO deposits (inner, hash, deadline, day, state) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    inner.0,
                    transaction.0,
                    i64::try_from(deadline).unwrap_or(i64::MAX),
                    today(),
                    SENDING
                ],
            )?;
            Ok(())
        })
    }

    fn set_state(&self, inner: &Hex32, state: u8) -> Result<(), JournalError> {
        self.with(|connection| {
            connection.execute(
                "UPDATE deposits SET state = ?1 WHERE inner = ?2",
                params![state, inner.0],
            )?;
            Ok(())
        })
    }

    pub fn submitted(&self, inner: &Hex32) -> Result<(), JournalError> {
        self.set_state(inner, SUBMITTED)
    }

    pub fn landed(&self, inner: &Hex32) -> Result<(), JournalError> {
        self.set_state(inner, LANDED)
    }

    pub fn forget(&self, inner: &Hex32) -> Result<(), JournalError> {
        self.with(|connection| {
            connection.execute("DELETE FROM deposits WHERE inner = ?1", [inner.0])?;
            Ok(())
        })
    }
}
