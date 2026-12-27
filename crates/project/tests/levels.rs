//! Our light levels against those a Java world stores (needs `LUMLITH_DATA` and `LUMLITH_JAVA`,
//! the game's folder). Run with `--ignored --nocapture`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use blocks::Registry;
use blocks::light::{BlockLight, SOLID, light_of};
use java::nbt::{Tag, read_root};
use project::{Folders, OpenWorld};
use scene::{RenderBox, Scene, Unwatched};
use trace::Levels;
use world::Dimension;

/// How far inside the box a cell must be to be compared: the air around our box lights it from
/// the sides, which the world around it does not.
const MARGIN: i32 = 17;

/// The block and sky levels of one section as stored.
struct Stored {
    block: Option<Vec<u8>>,
    sky: Option<Vec<u8>>,
}

/// The stored sections of a chunk whose light is done, by their height.
fn stored(world: &Path, cx: i32, cz: i32) -> Option<BTreeMap<i32, Stored>> {
    let new = world.join("dimensions/minecraft/overworld/region");
    let folder = if new.is_dir() {
        new
    } else {
        world.join("region")
    };
    let file = folder.join(format!("r.{}.{}.mca", cx >> 5, cz >> 5));
    let pos = world::ChunkPos { x: cx, z: cz };
    let bytes = java::region::read_chunk(&file, pos).ok()??;
    let (_, root) = read_root(&bytes).ok()?;
    let level = root.get("Level").unwrap_or(&root);
    let status = level.get("Status").or_else(|| level.get("status"))?;
    let lit = level.get("isLightOn").and_then(Tag::as_int) == Some(1);
    if !lit || !status.as_str()?.ends_with("full") {
        return None;
    }
    let sections = level.get("sections").or_else(|| level.get("Sections"))?;
    let bytes = |s: &Tag, key: &str| match s.get(key) {
        Some(Tag::ByteArray(b)) if b.len() == 2048 => Some(b.clone()),
        _ => None,
    };
    Some(
        sections
            .as_list()?
            .iter()
            .filter_map(|s| {
                let light = Stored {
                    block: bytes(s, "BlockLight"),
                    sky: bytes(s, "SkyLight"),
                };
                Some((s.get("Y")?.as_int()?, light))
            })
            .collect(),
    )
}

/// The stored block and sky level of a cell of a chunk.
fn levels_at(sections: &BTreeMap<i32, Stored>, x: i32, y: i32, z: i32) -> (u8, u8) {
    let at = ((y & 15) * 256 + (z & 15) * 16 + (x & 15)) as usize;
    let half = |b: &Vec<u8>| (b[at / 2] >> (4 * (at % 2))) & 15;
    let section = sections.get(&(y >> 4));
    let block = section.and_then(|s| s.block.as_ref()).map_or(0, half);
    // The game leaves out sky light it can tell from above: a section without it takes the
    // lowest layer of the next section above that has it, and is 15 above them all.
    let sky = match section.and_then(|s| s.sky.as_ref()) {
        Some(b) => half(b),
        None => sections
            .range((y >> 4) + 1..)
            .find_map(|(_, s)| s.sky.as_ref())
            .map_or(15, |b| {
                let at = at % 256;
                (b[at / 2] >> (4 * (at % 2))) & 15
            }),
    };
    (block, sky)
}

#[derive(Default)]
struct Differences {
    cells: u64,
    /// The sum of the differences and one example: ours and the game's, block then sky.
    sum: u64,
    example: (u8, u8, u8, u8, [i32; 3]),
}

fn compare(name: &str, heights: [i32; 2]) {
    let data = PathBuf::from(std::env::var_os("LUMLITH_DATA").expect("LUMLITH_DATA"));
    let folders = Folders {
        java_dir: Some(
            std::env::var_os("LUMLITH_JAVA")
                .expect("LUMLITH_JAVA")
                .into(),
        ),
        ..Folders::default()
    };
    let path = data.join(name);
    let world: OpenWorld = folders.open_world(path.to_str().unwrap()).unwrap();
    let packs = folders.packs_for(&world).unwrap();
    let [sx, sz] = world.spawn().unwrap_or([0, 0]);
    let (cx, cz) = (sx & !15, sz & !15);
    let bbox = RenderBox::new(
        Dimension::Overworld,
        [cx - 128, heights[0], cz - 128],
        [cx + 128, heights[1], cz + 128],
    )
    .unwrap();
    let mut registry = Registry::new();
    let mut cells = packs.cells(&mut registry);
    let scene: Scene = scene::build(world.source(), bbox, &mut cells).unwrap().0;
    let start = Instant::now();
    let ours = Levels::of(&scene, &registry, true, &Unwatched).unwrap();
    let took = start.elapsed();
    let kinds: Vec<(String, BlockLight)> = std::iter::once(("air".to_string(), Default::default()))
        .chain(scene.models().iter().map(|&id| {
            let states = registry.states(id);
            let name = states.first().map_or("air", |s| s.name.as_str());
            (name.to_string(), light_of(registry.get(id), states))
        }))
        .collect();
    let (mut total, mut same_block, mut same_sky, mut chunks) = (0u64, 0u64, 0u64, 0);
    let mut by_name: BTreeMap<String, Differences> = BTreeMap::new();
    for chunk_x in (bbox.min[0] >> 4)..(bbox.max[0] >> 4) {
        for chunk_z in (bbox.min[2] >> 4)..(bbox.max[2] >> 4) {
            let Some(sections) = stored(&path, chunk_x, chunk_z) else {
                continue;
            };
            chunks += 1;
            for y in heights[0]..heights[1] {
                for z in chunk_z * 16..chunk_z * 16 + 16 {
                    for x in chunk_x * 16..chunk_x * 16 + 16 {
                        let inside = |v: i32, a: usize| {
                            v >= bbox.min[a] + MARGIN && v < bbox.max[a] - MARGIN
                        };
                        let (kind_name, kind) = &kinds[usize::from(scene.cell(x, y, z))];
                        if !inside(x, 0) || !inside(z, 2) || kind.loss >= SOLID {
                            continue;
                        }
                        let byte = ours.get(x, y, z);
                        let (block, sky) = levels_at(&sections, x, y, z);
                        let (b, s) = (byte & 15, byte >> 4);
                        total += 1;
                        same_block += u64::from(b == block);
                        same_sky += u64::from(s == sky);
                        if b != block || s != sky {
                            let d = by_name.entry(kind_name.clone()).or_default();
                            d.cells += 1;
                            d.sum += u64::from(b.abs_diff(block) + s.abs_diff(sky));
                            d.example = (b, block, s, sky, [x, y, z]);
                        }
                    }
                }
            }
        }
    }
    let share = |n: u64| 100.0 * n as f64 / total as f64;
    println!(
        "{name}: {:?} blocks in {took:.2?}, {chunks} lit chunks, {total} non-solid cells, \
         block equal {:.3} %, sky equal {:.3} %",
        bbox.size(),
        share(same_block),
        share(same_sky),
    );
    let mut table: Vec<_> = by_name.into_iter().collect();
    table.sort_by_key(|(_, d)| std::cmp::Reverse(d.sum));
    for (block, d) in table.into_iter().take(12) {
        let (b, gb, s, gs, at) = d.example;
        println!(
            "  {block}: {} cells, sum {}; at {at:?} block {b} game {gb}, sky {s} game {gs}",
            d.cells, d.sum
        );
    }
    assert!(share(same_block) >= 99.5 && share(same_sky) >= 99.5);
}

#[test]
#[ignore = "needs the game and the Java worlds"]
fn levels_of_a_1_16_world() {
    compare("java-1165", [0, 256]);
}

#[test]
#[ignore = "needs the game and the Java worlds"]
fn levels_of_the_newest_world() {
    compare("java-test", [-64, 320]);
}

/// How long the levels of two boxes of the big town take (needs `LUMLITH_DATA` and
/// `LUMLITH_PACKS`).
#[test]
#[ignore = "needs the game and the big town"]
fn levels_of_big_boxes_are_quick() {
    let data = PathBuf::from(std::env::var_os("LUMLITH_DATA").expect("LUMLITH_DATA"));
    let folders = Folders {
        packs_dir: Some(
            std::env::var_os("LUMLITH_PACKS")
                .expect("LUMLITH_PACKS")
                .into(),
        ),
        ..Folders::default()
    };
    let world = folders
        .open_world(data.join("big-town").to_str().unwrap())
        .unwrap();
    let packs = folders.packs_for(&world).unwrap();
    let [x, z] = world.player().map_or([0, 0], |(_, p)| [p[0], p[2]]);
    for size in [[210, 160, 170], [512, 384, 512]] {
        let low = if size[1] == 384 { -64 } else { 0 };
        let min = [x - size[0] / 2, low, z - size[2] / 2];
        let max = std::array::from_fn(|a| min[a] + size[a]);
        let bbox = RenderBox::new(Dimension::Overworld, min, max).unwrap();
        let mut registry = Registry::new();
        let mut cells = packs.cells(&mut registry);
        let scene = scene::build(world.source(), bbox, &mut cells).unwrap().0;
        for _ in 0..3 {
            let start = Instant::now();
            let levels = Levels::of(&scene, &registry, true, &Unwatched).unwrap();
            println!(
                "{size:?}: {:.2?}; {} bytes of bricks, {} of the scene",
                start.elapsed(),
                levels.pool().len() + levels.top().len() * 4,
                scene.bytes()
            );
        }
    }
}
