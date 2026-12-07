//! Reader for the world database: a log-structured key-value store in the `db/` folder.

pub mod batch;
pub mod logfile;
pub mod manifest;
mod merged;
pub mod table;
pub mod varint;

pub use merged::{Db, DbStats, Entry, KeyIndex, Location};

#[cfg(test)]
mod testutil;
