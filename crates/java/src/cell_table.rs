//! What the cell rules need of a state, kept per thread so that asking takes no lock.
//!
//! The rules are asked for every cell on all threads; a shared lock, even a read lock, makes
//! the threads wait for each other. Each thread therefore keeps what it has worked out. It finds
//! it by the state's address, which needs no hashing of the state's texts, and confirms it by
//! comparing the state, since an address may be used again.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

use world::BlockState;

use crate::blockstates::Looks;

/// The most states a thread keeps; a full table starts over.
const MAX_STATES: usize = 1 << 14;
/// The most addresses; higher, as one state may lie at many of them.
const MAX_ADDRESSES: usize = 1 << 16;

/// What one thread knows of one state, each part worked out when first asked for.
pub(crate) struct Known {
    state: BlockState,
    /// How the state chooses among its looks.
    pub(crate) looks: OnceCell<Looks>,
    /// True when the state is a whole opaque cube.
    pub(crate) cube: OnceCell<bool>,
    /// True when the block stands beside the middle by its place.
    pub(crate) moves: OnceCell<bool>,
}

/// A fast hasher for addresses.
#[derive(Default)]
struct AddressHasher(u64);

impl Hasher for AddressHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_usize(usize::from(b));
        }
    }

    fn write_usize(&mut self, v: usize) {
        // The rotation brings the well mixed high bits down to where the map looks first.
        self.0 = (self.0 ^ v as u64)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(26);
    }
}

#[derive(Default)]
struct Table {
    /// The rules whose answers these are.
    owner: u64,
    by_address: HashMap<usize, Rc<Known>, BuildHasherDefault<AddressHasher>>,
    by_value: HashMap<BlockState, Rc<Known>>,
}

impl Table {
    fn known(&mut self, owner: u64, state: &BlockState) -> Rc<Known> {
        if self.owner != owner {
            self.by_address.clear();
            self.by_value.clear();
            self.owner = owner;
        }
        let address = std::ptr::from_ref(state).addr();
        if let Some(known) = self.by_address.get(&address)
            && known.state == *state
        {
            return Rc::clone(known);
        }
        // Another address of a state seen before, as each chunk of a map has its own.
        let known = match self.by_value.get(state) {
            Some(known) => Rc::clone(known),
            None => {
                if self.by_value.len() >= MAX_STATES {
                    self.by_value.clear();
                }
                let known = Rc::new(Known {
                    state: state.clone(),
                    looks: OnceCell::new(),
                    cube: OnceCell::new(),
                    moves: OnceCell::new(),
                });
                self.by_value.insert(state.clone(), Rc::clone(&known));
                known
            }
        };
        if self.by_address.len() >= MAX_ADDRESSES {
            self.by_address.clear();
        }
        self.by_address.insert(address, Rc::clone(&known));
        known
    }
}

thread_local! {
    static TABLE: RefCell<Table> = RefCell::default();
}

/// What this thread knows of `state` under the rules numbered `owner`; `owner` is never 0.
pub(crate) fn known(owner: u64, state: &BlockState) -> Rc<Known> {
    // The borrow ends here, so that working out a part may ask the table again.
    TABLE.with_borrow_mut(|table| table.known(owner, state))
}
