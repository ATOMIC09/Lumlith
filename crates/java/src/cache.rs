//! A small bounded store for what was read last, shared by many threads.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};

use world::{ChunkPos, Dimension};

use crate::region::Entry;

/// Parts that are locked on their own, so threads seldom wait for each other.
const SHARDS: usize = 16;

/// The chunk a value belongs to.
pub(crate) type Key = (Dimension, ChunkPos);

struct Shard<T> {
    values: HashMap<Key, (Entry, T)>,
    /// Keys from the oldest to the newest.
    order: VecDeque<Key>,
}

/// Values of the last chunks read, each with the table entry it was read at.
pub(crate) struct Cache<T> {
    shards: Vec<Mutex<Shard<T>>>,
    per_shard: usize,
}

impl<T: Clone> Cache<T> {
    pub(crate) fn new(size: usize) -> Cache<T> {
        Cache {
            shards: (0..SHARDS)
                .map(|_| {
                    Mutex::new(Shard {
                        values: HashMap::new(),
                        order: VecDeque::new(),
                    })
                })
                .collect(),
            per_shard: size.div_ceil(SHARDS),
        }
    }

    fn shard(&self, key: Key) -> MutexGuard<'_, Shard<T>> {
        let at = (key.1.x as usize).wrapping_mul(31) ^ key.1.z as usize;
        // Nothing panics while a shard is held half changed.
        self.shards[at % SHARDS]
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn put(&self, key: Key, entry: Entry, value: T) {
        let mut shard = self.shard(key);
        if shard.values.insert(key, (entry, value)).is_none() {
            shard.order.push_back(key);
        }
        while shard.order.len() > self.per_shard {
            if let Some(old) = shard.order.pop_front() {
                shard.values.remove(&old);
            }
        }
    }

    /// The value kept for `key`, if it was read at the same table entry.
    pub(crate) fn get(&self, key: Key, entry: Entry) -> Option<T> {
        let shard = self.shard(key);
        let (at, value) = shard.values.get(&key)?;
        (*at == entry).then(|| value.clone())
    }

    /// Keeps a value that is good for as long as the world is open.
    pub(crate) fn keep(&self, key: Key, value: T) {
        let entry = Entry {
            location: 0,
            timestamp: 0,
        };
        self.put(key, entry, value);
    }

    /// The value given to [`Cache::keep`], if it is still there.
    pub(crate) fn kept(&self, key: Key) -> Option<T> {
        self.shard(key).values.get(&key).map(|(_, v)| v.clone())
    }

    /// [`Cache::get`], removing the value.
    pub(crate) fn take(&self, key: Key, entry: Entry) -> Option<T> {
        let mut shard = self.shard(key);
        let (at, value) = shard.values.remove(&key)?;
        shard.order.retain(|k| *k != key);
        (at == entry).then_some(value)
    }
}
