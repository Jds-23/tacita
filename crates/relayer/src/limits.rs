use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const SECONDS_PER_DAY: u64 = 86_400;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct Spent {
    day: u64,
    stroops: u64,
}

pub struct SponsorBudget {
    path: PathBuf,
    per_day: u64,
    spent: Mutex<Spent>,
}

fn today() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() / SECONDS_PER_DAY)
}

fn store(path: &Path, spent: Spent) -> std::io::Result<()> {
    let temporary = path.with_extension("tmp");
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(&serde_json::to_vec(&spent)?)?;
    file.sync_all()?;
    std::fs::rename(temporary, path)
}

impl SponsorBudget {
    pub fn open(path: &Path, per_day: u64) -> std::io::Result<Self> {
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory)?;
        }
        let spent = match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Spent::default(),
            Err(error) => return Err(error),
        };
        store(path, spent)?;
        Ok(Self {
            path: path.to_owned(),
            per_day,
            spent: Mutex::new(spent),
        })
    }

    pub fn reserve(&self, stroops: u64) -> bool {
        let Ok(mut spent) = self.spent.lock() else {
            return false;
        };
        let day = today();
        let used = if spent.day == day { spent.stroops } else { 0 };
        let Some(total) = used.checked_add(stroops).filter(|total| *total <= self.per_day) else {
            return false;
        };
        let next = Spent { day, stroops: total };
        if store(&self.path, next).is_err() {
            return false;
        }
        *spent = next;
        true
    }

    pub fn refund(&self, stroops: u64) {
        let Ok(mut spent) = self.spent.lock() else {
            return;
        };
        if spent.day != today() {
            return;
        }
        let next = Spent {
            day: spent.day,
            stroops: spent.stroops.saturating_sub(stroops),
        };
        if store(&self.path, next).is_ok() {
            *spent = next;
        }
    }
}
