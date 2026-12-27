//! Finding blocks, biomes and signs in one dimension of a world.

mod groups;
mod read;
mod search;
mod spots;
#[cfg(test)]
mod tests;

pub use groups::BlockGroup;
pub use read::{BiomeHeld, BlockHeld, Holdings, SignHeld};
pub use search::{Group, HIT_LIMIT, Hits, TypedPlace, name_rank, parse_place};
pub use spots::{MOST_SPOTS, Sought, Spots};

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use ::bedrock::biome_names::biome_name;
use ::bedrock::shown_names;
use rayon::prelude::*;
use trace::Watch;
use world::{BlockState, ChunkPos, Dimension};

use crate::facts_count::key_order;
use crate::{Error, JobState, Kind, OpenWorld, Stage, other};

/// The chunks of a dimension, those that lie together in the files one after another.
fn chunks_of(world: &OpenWorld, dim: Dimension) -> Result<Vec<ChunkPos>, Error> {
    let mut chunks = world.source().chunks(dim).map_err(other)?;
    if world.bedrock().is_some() {
        chunks.sort_by_key(|&pos| key_order(pos));
    }
    Ok(chunks)
}

/// Runs `add` for every chunk on all cores, each thread adding to its own `T`; `None` when
/// `state` was cancelled. There are never more `T` than threads.
fn for_chunks<T: Default + Send>(
    chunks: &[ChunkPos],
    state: &JobState,
    add: impl Fn(&mut T, ChunkPos) + Sync,
) -> Option<Vec<T>> {
    state.set_stage(Stage::World);
    let slots: Vec<Mutex<T>> = (0..=rayon::current_num_threads())
        .map(|_| Mutex::default())
        .collect();
    let total = chunks.len() as u64;
    let done = AtomicU64::new(0);
    chunks.par_iter().for_each(|&pos| {
        if state.cancelled() {
            return;
        }
        let slot = rayon::current_thread_index().unwrap_or(slots.len() - 1) % slots.len();
        add(
            &mut slots[slot].lock().unwrap_or_else(PoisonError::into_inner),
            pos,
        );
        let done = 1 + done.fetch_add(1, Ordering::Relaxed);
        // Not for every chunk: a listener redraws on each report.
        if done.is_multiple_of(64) || done == total {
            Watch::progress(state, done, total);
        }
    });
    (!state.cancelled()).then(|| {
        slots
            .into_iter()
            .map(|s| s.into_inner().unwrap_or_else(PoisonError::into_inner))
            .collect()
    })
}

/// An id in words: `oak_log` is `Oak log`.
fn words(path: &str) -> String {
    let words = path.replace('_', " ");
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => words,
    }
}

/// The namespace and the rest of an id; without one it is the game's.
fn split_id(id: &str) -> (&str, &str) {
    id.split_once(':').unwrap_or(("minecraft", id))
}

/// Small letters, `_` as a space and single spaces: how names are compared.
fn fold(text: &str) -> String {
    let lower = text.to_lowercase().replace('_', " ");
    lower.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The readable name of a block id. Ids that players know by one name share it, such as
/// `furnace` and `lit_furnace` in Bedrock.
fn block_name(world: &OpenWorld, id: &str) -> String {
    let (space, path) = split_id(id);
    match &world.kind {
        Kind::Bedrock(..) if space == "minecraft" => {
            shown_names::block(&BlockState::new(id, Vec::new()))
        }
        _ => words(path),
    }
}

/// The identifier and the readable name of a Bedrock biome number.
fn bedrock_biome(id: i32) -> (String, String) {
    let identifier = biome_name(id).map_or_else(|| format!("biome_{id}"), str::to_owned);
    let name = shown_names::biome(id).unwrap_or_else(|| words(&identifier));
    (identifier, name)
}
