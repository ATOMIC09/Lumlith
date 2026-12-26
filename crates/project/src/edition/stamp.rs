//! What a cache file says of the world and the game it was made with. A scan depends on both: a
//! block the game does not have is taken as a full cube, so a file of another game is wrong.

use std::path::Path;

use ::bedrock::packs::{Location, PackStack};
use ::java::versions::Version;
use world::WorldSource;

use super::Packs;
use crate::facts::manifest_version;

/// FNV-1a 64 over the parts given to it, each with its length so that they cannot run together.
struct Hash(u64);

impl Hash {
    fn new() -> Hash {
        Hash(0xcbf2_9ce4_8422_2325)
    }

    fn part(&mut self, bytes: &[u8]) {
        let len = (bytes.len() as u64).to_le_bytes();
        for &b in len.iter().chain(bytes) {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// The stamp of the Bedrock packs of `dir`: the game's version where its manifest is there, and
/// what was read of the packs (their names, the files in them and the merged game JSON). Nothing
/// more is asked of the disk, as there are thousands of files.
pub(super) fn bedrock(dir: &Path, stack: &PackStack) -> Vec<u8> {
    let mut hash = Hash::new();
    hash.part(manifest_version(dir).unwrap_or_default().as_bytes());
    for pack in &stack.packs {
        hash.part(pack.name.as_bytes());
    }
    let mut files: Vec<_> = stack.files.iter().collect();
    files.sort_unstable_by_key(|(key, _)| *key);
    for (key, file) in files {
        hash.part(key.as_bytes());
        hash.part(file.ext.as_bytes());
        hash.part(&(file.pack as u64).to_le_bytes());
        // Loose files have no size without asking the disk.
        if let Location::Archive { size, .. } = file.location {
            hash.part(&size.to_le_bytes());
        }
    }
    for merged in [&stack.blocks, &stack.terrain, &stack.flipbooks] {
        for (key, value) in merged {
            hash.part(key.as_bytes());
            hash.part(value.to_string().as_bytes());
        }
    }
    format!("bedrock {:016x}", hash.0).into_bytes()
}

/// The stamp of a Java game: what its jar says of its version and the jar's size.
pub(super) fn java(jar: &Path, version: &Version) -> Vec<u8> {
    let size = std::fs::metadata(jar).map_or(0, |m| m.len());
    format!("java {} {} {size}", version.id, version.data_version).into_bytes()
}

impl Packs {
    /// What the cache files of `world` drawn with these files carry; `None`, so no cache, for a
    /// world that cannot say when its data changed.
    pub fn cache_stamp(&self, world: &dyn WorldSource) -> Option<Vec<u8>> {
        let world = world.stamp()?;
        let mut stamp = (world.len() as u32).to_le_bytes().to_vec();
        stamp.extend(world);
        stamp.extend(&self.stamp);
        Some(stamp)
    }
}
