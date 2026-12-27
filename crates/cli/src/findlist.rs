//! `lumlith find`: what a typed text finds in a world, and where one block or biome is.

use std::time::Instant;

use project::{Group, Holdings, JobState, OpenWorld, Sought};
use world::Dimension;

use super::{Options, dimension_name, error_text, folders};

/// The positions printed without `--limit`.
const SHOWN: usize = 10;

/// Adds a group of hits under its name.
fn add_group<T>(out: &mut String, title: &str, group: &Group<T>, line: impl Fn(&T) -> String) {
    if group.shown.is_empty() {
        return;
    }
    out.push_str(&format!("{title}\n"));
    for hit in &group.shown {
        out.push_str(&format!("  {}\n", line(hit)));
    }
    if group.more > 0 {
        out.push_str(&format!("  {} more\n", group.more));
    }
}

/// The hits of the search of `text`.
fn hits(
    world: &OpenWorld,
    dim: Dimension,
    text: &str,
    near: [i32; 2],
    out: &mut String,
) -> Result<(), String> {
    let start = Instant::now();
    let held = Holdings::read(world, dim, &JobState::default()).map_err(error_text)?;
    let Some(held) = held else {
        return Ok(());
    };
    let read_time = start.elapsed().as_secs_f64();
    let start = Instant::now();
    let found = held.search(text, near);
    let search_time = start.elapsed().as_secs_f64() * 1000.0;

    out.push_str(&format!(
        "held  {} block names, {} blocks, {} biomes, {} signs\n",
        held.blocks.len(),
        held.blocks.iter().map(|b| b.number).sum::<u64>(),
        held.biomes.len(),
        held.signs.len()
    ));
    add_group(out, "biomes", &found.biomes, |b| {
        format!("{}  {} chunks  {}", b.name, b.chunks, b.id)
    });
    add_group(out, "signs", &found.signs, |s| {
        let [x, y, z] = s.pos;
        format!("{x},{y},{z}  {:?}", s.text)
    });
    add_group(out, "blocks", &found.blocks, |b| {
        format!("{}  {}  {}", b.name, b.number, b.ids.join(" "))
    });
    out.push_str(&format!(
        "time  read {read_time:.2} s, search {search_time:.2} ms\n"
    ));
    Ok(())
}

/// The number, groups and first positions of a block or biome.
fn spots(
    world: &OpenWorld,
    dim: Dimension,
    sought: Sought<'_>,
    near: [i32; 2],
    limit: usize,
    out: &mut String,
) -> Result<(), String> {
    let start = Instant::now();
    let spots = world
        .spots(dim, sought, near, &JobState::default())
        .map_err(error_text)?;
    let Some(spots) = spots else {
        return Ok(());
    };
    let time = start.elapsed().as_secs_f64();
    out.push_str(&format!(
        "total  {} in {} chunks\n",
        spots.total,
        spots.chunks.len()
    ));
    if matches!(sought, Sought::Block(_)) {
        out.push_str(&format!("groups  {}\n", spots.groups.len()));
        for group in spots.groups.iter().take(limit) {
            let [x, y, z] = group.nearest;
            out.push_str(&format!("group  {}  {x},{y},{z}\n", group.number));
        }
    }
    out.push_str(&format!("time  {time:.2} s\n"));
    for [x, y, z] in spots.nearest.iter().take(limit) {
        out.push_str(&format!("{x},{y},{z}\n"));
    }
    Ok(())
}

/// Builds the text printed by `lumlith find`. Without `--near` the spawn point is used.
pub fn find_command(spec: &str, text: &str, opts: &Options) -> Result<String, String> {
    let world = folders(opts).open_world(spec).map_err(error_text)?;
    let dim = opts.dim.unwrap_or(Dimension::Overworld);
    let near = opts.near.or_else(|| world.spawn()).unwrap_or([0, 0]);
    let mut out = format!(
        "world  {spec}\ndimension  {}\nnear  {} {}\n",
        dimension_name(dim),
        near[0],
        near[1]
    );
    let sought = match (&opts.block, &opts.biome) {
        (Some(block), _) => Some(Sought::Block(block)),
        (None, Some(biome)) => Some(Sought::Biome(biome)),
        (None, None) => None,
    };
    match sought {
        Some(sought) => {
            let limit = opts.limit.unwrap_or(SHOWN);
            spots(&world, dim, sought, near, limit, &mut out)?;
        }
        None => hits(&world, dim, text, near, &mut out)?,
    }
    Ok(out)
}
