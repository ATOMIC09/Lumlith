//! The data blocks decoded last, shared by all threads: the records of one chunk and of its
//! neighbours lie in the same blocks, so a block is read and inflated once for all of them.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use world::WorldError;

use super::table::{BlockHandle, DataBlock, read_block};

/// The bytes of blocks kept, unless those in use need more.
const BUDGET: usize = 128 << 20;

/// Table number and handle of a block.
type Key = (u32, u64, u64);

/// One block, filled by the first thread that asks for it while the others wait.
#[derive(Default)]
struct Slot {
    block: Mutex<Option<Arc<DataBlock>>>,
    /// Asked for again since it was last up for dropping.
    used: AtomicBool,
    size: AtomicUsize,
}

#[derive(Default)]
struct Slots {
    map: HashMap<Key, Arc<Slot>>,
    /// The filled slots, the next to look at for dropping first.
    order: VecDeque<Key>,
    /// The bytes of the filled slots.
    bytes: usize,
}

impl Slots {
    /// Drops blocks not asked for lately until the rest fit into `budget`.
    fn trim(&mut self, budget: usize) {
        while self.bytes > budget {
            let Some(key) = self.order.pop_front() else {
                break;
            };
            let Some(slot) = self.map.get(&key) else {
                continue;
            };
            if slot.used.swap(false, Ordering::Relaxed) {
                self.order.push_back(key);
                continue;
            }
            self.bytes -= slot.size.load(Ordering::Relaxed);
            self.map.remove(&key);
        }
    }
}

/// See the module text.
#[derive(Default)]
pub(super) struct BlockCache(Mutex<Slots>);

impl BlockCache {
    /// Block `block` of table number `file` at `path`. A block that cannot be read is not kept,
    /// so every ask for it gives its error.
    pub(super) fn get(
        &self,
        file: u32,
        path: &Path,
        block: BlockHandle,
    ) -> Result<Arc<DataBlock>, WorldError> {
        // A lock is poisoned only by a panic, and no change under one is left half done.
        let slots = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (file, block.offset, block.size);
        let slot = slots().map.entry(key).or_default().clone();
        let mut held = slot.block.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(b) = &*held {
            slot.used.store(true, Ordering::Relaxed);
            return Ok(b.clone());
        }
        let read = Arc::new(read_block(path, block)?);
        *held = Some(read.clone());
        slot.size.store(read.size(), Ordering::Relaxed);
        drop(held);
        let mut slots = slots();
        slots.bytes += read.size();
        slots.order.push_back(key);
        slots.trim(BUDGET);
        Ok(read)
    }
}
