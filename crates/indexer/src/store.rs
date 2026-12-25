use core::fmt;
use std::path::Path;

use api::pool::PoolEvent;
use rusqlite::{Connection, OptionalExtension, params};
use spec::hash::Digest;
use spec::note::{DIGEST_BYTES, decode_digest, encode_digest};

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS origin (single INTEGER PRIMARY KEY CHECK (single = 0), pool TEXT NOT NULL,
        ledger INTEGER NOT NULL) STRICT;
    CREATE TABLE IF NOT EXISTS leaves (position INTEGER PRIMARY KEY, digest BLOB NOT NULL) STRICT;
    CREATE TABLE IF NOT EXISTS events (first_leaf INTEGER PRIMARY KEY, body TEXT NOT NULL) STRICT;
";

#[derive(Debug)]
pub enum StoreError {
    Database(rusqlite::Error),
    Directory(std::io::Error),
    OtherPool,
    Corrupted,
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database(error) => write!(formatter, "database: {error}"),
            Self::Directory(error) => write!(formatter, "data directory: {error}"),
            Self::OtherPool => formatter.write_str("database belongs to another pool"),
            Self::Corrupted => formatter.write_str("database is corrupted"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error)
    }
}

pub struct Store {
    connection: Connection,
}

pub struct Contents {
    pub ledger: u32,
    pub leaves: Vec<Digest>,
}

fn encode_event(event: &PoolEvent) -> Result<String, StoreError> {
    serde_json::to_string(event).map_err(|_| StoreError::Corrupted)
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory).map_err(StoreError::Directory)?;
        }
        let connection = Connection::open(path)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        connection.execute_batch(SCHEMA)?;
        Ok(Self { connection })
    }

    pub fn load(&self, pool: &str, first_ledger: u32) -> Result<Contents, StoreError> {
        let origin: Option<(String, u32)> = self
            .connection
            .query_row("SELECT pool, ledger FROM origin", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        let ledger = match origin {
            Some((stored, _)) if stored != pool => return Err(StoreError::OtherPool),
            Some((_, ledger)) => ledger,
            None => {
                let ledger = first_ledger.saturating_sub(1);
                self.connection.execute(
                    "INSERT INTO origin (single, pool, ledger) VALUES (0, ?1, ?2)",
                    params![pool, ledger],
                )?;
                ledger
            }
        };
        let mut statement = self
            .connection
            .prepare("SELECT position, digest FROM leaves ORDER BY position")?;
        let mut rows = statement.query([])?;
        let mut leaves = Vec::new();
        while let Some(row) = rows.next()? {
            let position: u32 = row.get(0)?;
            let digest: [u8; DIGEST_BYTES] = row.get(1)?;
            if position as usize != leaves.len() {
                return Err(StoreError::Corrupted);
            }
            leaves.push(decode_digest(&digest).map_err(|_| StoreError::Corrupted)?);
        }
        Ok(Contents { ledger, leaves })
    }

    pub fn commit(
        &mut self,
        ledger: u32,
        first_leaf: u32,
        leaves: &[Digest],
        events: &[PoolEvent],
    ) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        {
            let mut insert = transaction.prepare("INSERT INTO leaves (position, digest) VALUES (?1, ?2)")?;
            for (position, leaf) in (first_leaf..).zip(leaves) {
                insert.execute(params![position, encode_digest(leaf)])?;
            }
            let mut insert = transaction.prepare("INSERT OR IGNORE INTO events (first_leaf, body) VALUES (?1, ?2)")?;
            for event in events {
                insert.execute(params![event.first_leaf, encode_event(event)?])?;
            }
            transaction.execute("UPDATE origin SET ledger = ?1", params![ledger])?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn events(&self, from: u32, end: u32, limit: u32) -> Result<Vec<PoolEvent>, StoreError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT body FROM events WHERE first_leaf >= ?1 AND first_leaf < ?2 ORDER BY first_leaf LIMIT ?3",
        )?;
        let mut rows = statement.query(params![from, end, limit])?;
        let mut events = Vec::new();
        while let Some(row) = rows.next()? {
            let body: String = row.get(0)?;
            events.push(serde_json::from_str(&body).map_err(|_| StoreError::Corrupted)?);
        }
        Ok(events)
    }
}
