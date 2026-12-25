use core::hash::BuildHasher;
use std::collections::HashMap;
use std::hash::RandomState;
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::policy::PerMinute;

const MAXIMUM_CLIENTS: usize = 10_000;
const PREFIX_BYTES: usize = 8;
const SECONDS_PER_MINUTE: f64 = 60.0;
const SECONDS_PER_DAY: u64 = 86_400;

struct Bucket {
    capacity: f64,
    tokens: f64,
    updated: Instant,
}

impl Bucket {
    fn new(per_minute: u32, now: Instant) -> Self {
        Self {
            capacity: f64::from(per_minute),
            tokens: f64::from(per_minute),
            updated: now,
        }
    }

    fn refill(&mut self, now: Instant) {
        let elapsed = now.duration_since(self.updated).as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.capacity / SECONDS_PER_MINUTE).min(self.capacity);
        self.updated = now;
    }

    fn is_full(&self) -> bool {
        self.tokens >= self.capacity
    }

    fn has_token(&self) -> bool {
        self.tokens >= 1.0
    }
}

struct Buckets {
    total: Bucket,
    clients: HashMap<u64, Bucket>,
}

pub struct RateLimit {
    limit: PerMinute,
    hasher: RandomState,
    buckets: Mutex<Buckets>,
}

fn network_prefix(address: IpAddr) -> [u8; PREFIX_BYTES] {
    match address.to_canonical() {
        IpAddr::V4(address) => {
            let octets = address.octets();
            core::array::from_fn(|index| octets.get(index).copied().unwrap_or(0))
        }
        IpAddr::V6(address) => {
            let octets = address.octets();
            core::array::from_fn(|index| octets[index])
        }
    }
}

impl RateLimit {
    pub fn new(limit: PerMinute) -> Self {
        Self {
            limit,
            hasher: RandomState::new(),
            buckets: Mutex::new(Buckets {
                total: Bucket::new(limit.total, Instant::now()),
                clients: HashMap::new(),
            }),
        }
    }

    pub fn admit(&self, address: IpAddr) -> bool {
        let client = self.hasher.hash_one(network_prefix(address));
        let now = Instant::now();
        let Ok(mut buckets) = self.buckets.lock() else {
            return false;
        };
        let Buckets { total, clients } = &mut *buckets;
        if clients.len() >= MAXIMUM_CLIENTS && !clients.contains_key(&client) {
            clients.retain(|_, bucket| {
                bucket.refill(now);
                !bucket.is_full()
            });
            if clients.len() >= MAXIMUM_CLIENTS {
                return false;
            }
        }
        let bucket = clients
            .entry(client)
            .or_insert_with(|| Bucket::new(self.limit.client, now));
        bucket.refill(now);
        total.refill(now);
        if !bucket.has_token() || !total.has_token() {
            return false;
        }
        bucket.tokens -= 1.0;
        total.tokens -= 1.0;
        true
    }
}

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
