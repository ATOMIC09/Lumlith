//! Reads every chunk of every dimension of a world and prints what it found.
//!
//! `cargo run --release -p java --example read_all -- <world folder>`

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::time::Instant;

use java::JavaWorld;
use rayon::prelude::*;
use world::{AIR, BlockState, Chunk, SectionLayer, WorldError, WorldSource};

#[derive(Default)]
struct Counts {
    finished: u64,
    unfinished: u64,
    damaged: u64,
    sections: u64,
    cells: u64,
    wet: u64,
    states: HashSet<BlockState>,
    biomes: BTreeSet<String>,
}

/// An air cell, also one that only shows parts of something beside it.
fn is_air(state: &BlockState) -> bool {
    state.is_air() || state.name == AIR
}

/// Cells of a layer that are not air.
fn filled(layer: &SectionLayer) -> u64 {
    if layer.indices.is_empty() {
        return if is_air(&layer.palette[0]) { 0 } else { 4096 };
    }
    let air: Vec<bool> = layer.palette.iter().map(is_air).collect();
    let full = layer.indices.iter().filter(|i| !air[usize::from(**i)]);
    full.count() as u64
}

impl Counts {
    fn add_chunk(&mut self, chunk: &Chunk) {
        self.finished += 1;
        for section in &chunk.sections {
            self.sections += 1;
            self.cells += filled(&section.layers[0]);
            self.wet += section.layers.get(1).map_or(0, filled);
            for state in section.layers.iter().flat_map(|l| &l.palette) {
                if !is_air(state) && !self.states.contains(state) {
                    self.states.insert(state.clone());
                }
            }
        }
    }

    fn merge(mut self, other: Counts) -> Counts {
        self.finished += other.finished;
        self.unfinished += other.unfinished;
        self.damaged += other.damaged;
        self.sections += other.sections;
        self.cells += other.cells;
        self.wet += other.wet;
        self.states.extend(other.states);
        self.biomes.extend(other.biomes);
        self
    }
}

fn main() -> Result<(), WorldError> {
    let Some(folder) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: read_all <world folder>");
        std::process::exit(2);
    };
    let start = Instant::now();
    let world = JavaWorld::open(&folder)?;
    println!(
        "data version {}, game {}, spawn {:?}, opened in {:.2} s",
        world.data_version(),
        world.version_name().unwrap_or("?"),
        world.spawn(),
        start.elapsed().as_secs_f64()
    );
    for dim in world.dimensions() {
        let began = Instant::now();
        let chunks = world.chunks(dim)?;
        let counts = chunks
            .par_iter()
            .fold(Counts::default, |mut counts, &pos| {
                let read = world
                    .read_chunk(dim, pos)
                    .and_then(|c| Ok((c, world.chunk_biomes(dim, pos)?)));
                match read {
                    Ok((Some(chunk), biomes)) => {
                        counts.add_chunk(&chunk);
                        for name in biomes.iter().flat_map(|b| b.names()) {
                            if !counts.biomes.contains(name) {
                                counts.biomes.insert(name.clone());
                            }
                        }
                    }
                    Ok((None, _)) => counts.unfinished += 1,
                    Err(e) => {
                        eprintln!("chunk {} {}: {e}", pos.x, pos.z);
                        counts.damaged += 1;
                    }
                }
                counts
            })
            .reduce(Counts::default, Counts::merge);
        println!(
            "{dim:?}: listed {}, finished {}, unfinished {}, damaged {}, sections {}, \
             cells {}, water in layer 1 {}, states {}, time {:.2} s",
            chunks.len(),
            counts.finished,
            counts.unfinished,
            counts.damaged,
            counts.sections,
            counts.cells,
            counts.wet,
            counts.states.len(),
            began.elapsed().as_secs_f64()
        );
        let names: Vec<&str> = counts
            .biomes
            .iter()
            .map(|n| n.trim_start_matches("minecraft:"))
            .collect();
        println!("  biomes ({}): {}", names.len(), names.join(" "));
    }
    println!("total {:.2} s", start.elapsed().as_secs_f64());
    Ok(())
}
