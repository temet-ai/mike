use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, Weak};

use tokio::time::Instant;
use uuid::Uuid;

use super::{Flight, Placement, Unknown};

const SHARDS: usize = 256;
const WIDTH: usize = 8;
pub(super) const CAPACITY: usize = SHARDS * WIDTH;

#[derive(Debug)]
pub(super) struct Entry {
    pub key: Uuid,
    pub token: u64,
    pub epoch: u64,
    pub revision: i64,
    pub status: Placement,
    pub retry: Option<Instant>,
    pub loading: Weak<Flight>,
    used: u64,
}

impl Entry {
    pub fn finish(&mut self, status: Placement) {
        self.status = status;
        self.loading = Weak::new();
        self.retry = match status {
            Placement::Resolved(_) => None,
            Placement::Unresolved => Some(Instant::now() + std::time::Duration::from_secs(60)),
            Placement::Absent => Some(Instant::now() + std::time::Duration::from_secs(1)),
            Placement::Unknown(Unknown::Unavailable | Unknown::Timeout) => {
                Some(Instant::now() + std::time::Duration::from_millis(250))
            }
            Placement::Unknown(_) => None,
        };
    }

    pub fn available(&self) -> Option<Placement> {
        if self.retry.is_some_and(|until| Instant::now() >= until) {
            return None;
        }
        match self.status {
            Placement::Unknown(_) if self.retry.is_none() => None,
            value => Some(value),
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Shard {
    seq: u64,
    entries: [Option<Entry>; WIDTH],
}

impl Shard {
    pub fn has_space(&self) -> bool {
        self.entries.last().is_some_and(Option::is_none)
    }

    pub fn find(&mut self, key: Uuid) -> Option<&mut Entry> {
        self.entries
            .iter_mut()
            .flatten()
            .find(|entry| entry.key == key)
    }

    pub fn touch(&mut self, key: Uuid) -> Option<&mut Entry> {
        self.seq += 1;
        let tick = self.seq;
        let entry = self.find(key)?;
        entry.used = tick;
        Some(entry)
    }

    fn slot(&self, key: Uuid) -> usize {
        let mut oldest = 0;
        let mut age = u64::MAX;
        for (index, slot) in self.entries.iter().enumerate() {
            let Some(entry) = slot else { return index };
            if entry.key == key {
                return index;
            }
            if entry.used < age {
                oldest = index;
                age = entry.used;
            }
        }
        oldest
    }

    pub fn replace(&mut self, key: Uuid, count: &AtomicUsize) -> &mut Entry {
        let index = self.slot(key);
        self.seq += 1;
        let slot = &mut self.entries[index];
        if slot.is_none() {
            count.fetch_add(1, Ordering::Relaxed);
        }
        slot.insert(Entry {
            key,
            token: self.seq,
            epoch: self.seq,
            revision: -1,
            used: self.seq,
            status: Placement::Unknown(Unknown::Invalidated),
            retry: None,
            loading: Weak::new(),
        })
    }

    pub fn advance(&mut self, key: Uuid) -> Option<&mut Entry> {
        self.seq += 1;
        let token = self.seq;
        let entry = self.find(key)?;
        entry.token = token;
        Some(entry)
    }

    pub fn invalidate(&mut self, key: Uuid) -> Option<u64> {
        let entry = self.advance(key)?;
        entry.epoch = entry.token;
        entry.finish(Placement::Unknown(Unknown::Invalidated));
        Some(entry.token)
    }
}

#[derive(Debug)]
pub(super) struct Storage {
    hash: RandomState,
    shards: Box<[Mutex<Shard>]>,
    pub count: AtomicUsize,
}

impl Default for Storage {
    fn default() -> Self {
        Self {
            hash: RandomState::new(),
            shards: (0..SHARDS).map(|_| Mutex::new(Shard::default())).collect(),
            count: AtomicUsize::new(0),
        }
    }
}

impl Storage {
    pub fn shard(&self, key: Uuid) -> MutexGuard<'_, Shard> {
        let shard = &self.shards[self.hash.hash_one(key) as usize % SHARDS];
        for _ in 0..4 {
            if let Ok(guard) = shard.try_lock() {
                return guard;
            }
            std::hint::spin_loop();
        }
        shard.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn invalidate_all(&self) -> Vec<(Uuid, u64)> {
        let mut tickets = Vec::with_capacity(CAPACITY);
        for shard in &self.shards {
            let mut shard = shard.lock().unwrap_or_else(PoisonError::into_inner);
            let Shard { seq, entries } = &mut *shard;
            for entry in entries.iter_mut().flatten() {
                *seq += 1;
                entry.token = *seq;
                entry.epoch = entry.token;
                entry.finish(Placement::Unknown(Unknown::Invalidated));
                tickets.push((entry.key, entry.token));
            }
        }
        tickets
    }

    pub fn bytes(&self) -> usize {
        std::mem::size_of_val(&*self.shards) + std::mem::size_of::<Self>()
    }
}
