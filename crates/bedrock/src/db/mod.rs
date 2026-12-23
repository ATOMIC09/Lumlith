//! Reader for the world database: a log-structured key-value store in the `db/` folder.

pub mod batch;
mod block_cache;
pub mod logfile;
pub mod manifest;
mod merged;
pub mod table;
pub mod varint;

pub use merged::{Db, DbStats, Entry, KeyIndex, Location};

#[cfg(test)]
pub(crate) mod testutil;
