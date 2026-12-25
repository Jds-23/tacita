use core::hash::BuildHasher;
use std::collections::HashMap;
use std::hash::RandomState;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;

pub const MINUTE: Duration = Duration::from_secs(60);
pub const DAY: Duration = Duration::from_secs(86_400);
const MAXIMUM_CLIENTS: usize = 10_000;
const PREFIX_BYTES: usize = 8;

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    pub client: u32,
    pub total: u32,
}

impl Limit {
    pub fn is_usable(self) -> bool {
        self.client > 0 && self.total > 0
    }
}

struct Bucket {
    capacity: f64,
    period: Duration,
    tokens: f64,
    updated: Instant,
}

impl Bucket {
    fn new(capacity: u32, period: Duration, now: Instant) -> Self {
        Self {
            capacity: f64::from(capacity),
            period,
            tokens: f64::from(capacity),
            updated: now,
        }
    }

    fn refill(&mut self, now: Instant) {
        let elapsed = now.duration_since(self.updated).as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.capacity / self.period.as_secs_f64()).min(self.capacity);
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
    limit: Limit,
    period: Duration,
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
    pub fn new(limit: Limit, period: Duration) -> Self {
        Self {
            limit,
            period,
            hasher: RandomState::new(),
            buckets: Mutex::new(Buckets {
                total: Bucket::new(limit.total, period, Instant::now()),
                clients: HashMap::new(),
            }),
        }
    }

    pub fn has_room(&self, address: IpAddr) -> bool {
        self.check(address, 0.0)
    }

    pub fn admit(&self, address: IpAddr) -> bool {
        self.check(address, 1.0)
    }

    fn check(&self, address: IpAddr, taken: f64) -> bool {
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
            .or_insert_with(|| Bucket::new(self.limit.client, self.period, now));
        bucket.refill(now);
        total.refill(now);
        if !bucket.has_token() || !total.has_token() {
            return false;
        }
        bucket.tokens -= taken;
        total.tokens -= taken;
        true
    }
}
