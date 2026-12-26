//! The column tints against a plain way of making them (needs `LUMLITH_DATA` and
//! `LUMLITH_PACKS`).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use bedrock::BedrockWorld;
use bedrock::biome_names::biome_name;
use bedrock::biomes::read_chunk_biomes;
use bedrock::packs::PackStack;
use bedrock::scene_cells::BedrockCells;
use blocks::Registry;
use blocks::surface::{ColumnTints, TINT_MARGIN, TintColours, blend_columns};
use project::{Folders, column_tints};
use project::{Tints, WorldBiomes};
use scene::{RenderBox, Scene, build};
use world::{ChunkPos, Dimension, WorldSource};

fn scene_of(world: &BedrockWorld, stack: &PackStack, bbox: RenderBox) -> Scene {
    let mut registry = Registry::new();
    let mut cells = BedrockCells::new(stack, &mut registry);
    build(world, bbox, &mut cells).unwrap().0
}

/// The plain way: every column, the margin's too, from a scene of the widened box.
fn plain(
    world: &BedrockWorld,
    bbox: RenderBox,
    stack: &PackStack,
    biome_tints: &Tints,
    default: &TintColours,
) -> (ColumnTints, usize) {
    let m = TINT_MARGIN as i32;
    let (min, max) = (bbox.min, bbox.max);
    let wide = RenderBox::new(
        bbox.dim,
        [min[0] - m, min[1], min[2] - m],
        [max[0] + m, max[1], max[2] + m],
    )
    .unwrap();
    let scene = scene_of(world, stack, wide);
    let mut seen = HashSet::new();
    let mut chunks = HashMap::new();
    let mut grid = Vec::new();
    for z in wide.min[2]..wide.max[2] {
        for x in wide.min[0]..wide.max[0] {
            let top = (min[1]..max[1]).rev().find(|&y| scene.cell(x, y, z) != 0);
            let id = top.and_then(|y| {
                let pos = ChunkPos {
                    x: x.div_euclid(16),
                    z: z.div_euclid(16),
                };
                chunks
                    .entry((pos.x, pos.z))
                    .or_insert_with(|| read_chunk_biomes(world, bbox.dim, pos).unwrap())
                    .as_ref()
                    .and_then(|c| c.id_at(x.rem_euclid(16) as usize, y, z.rem_euclid(16) as usize))
            });
            if let Some(id) = id
                && (min[0]..max[0]).contains(&x)
                && (min[2]..max[2]).contains(&z)
            {
                seen.insert(id);
            }
            grid.push(
                id.and_then(biome_name)
                    .and_then(|name| biome_tints.colours(name).ok()),
            );
        }
    }
    let [width, _, depth] = bbox.size();
    let tints = blend_columns(min[0], min[2], width, depth, &grid, default);
    (tints, seen.len())
}

#[test]
fn the_tints_equal_the_plain_way() {
    let (Some(data), Some(packs)) = (
        std::env::var_os("LUMLITH_DATA"),
        std::env::var_os("LUMLITH_PACKS"),
    ) else {
        eprintln!("LUMLITH_DATA or LUMLITH_PACKS is not set; skipping");
        return;
    };
    let folders = Folders {
        packs_dir: Some(PathBuf::from(packs)),
        ..Folders::default()
    };
    let packs = folders.open_packs().unwrap();
    let biome_tints = packs.load_tints().unwrap();
    let default = biome_tints.colours("plains").unwrap();
    let data = PathBuf::from(data);
    let check = |world: &BedrockWorld, min: [i32; 3], max: [i32; 3]| {
        let bbox = RenderBox::new(Dimension::Overworld, min, max).unwrap();
        let scene = scene_of(world, packs.bedrock().unwrap(), bbox);
        let new = column_tints(
            world,
            &WorldBiomes::Bedrock(world),
            &scene,
            &biome_tints,
            &default,
        )
        .unwrap();
        let old = plain(
            world,
            bbox,
            packs.bedrock().unwrap(),
            &biome_tints,
            &default,
        );
        assert_eq!(new.1, old.1, "biomes of {min:?} {max:?}");
        assert!(new.0 == old.0, "tints of {min:?} {max:?} differ");
        // Something to compare: not the default everywhere.
        eprintln!("{min:?} {max:?}: {} biomes", new.1);
        assert!(new.1 > 0);
    };

    let town = BedrockWorld::open(&data.join("big-town")).unwrap();
    // Full height, a top that cuts through buildings, and the edge of the land. The odd corners
    // put the margin both inside a chunk and in the next one.
    check(&town, [-30, -64, -10], [226, 320, 246]);
    check(&town, [-32, -64, -16], [224, 80, 240]);
    let land = town.chunks(Dimension::Overworld).unwrap();
    let west = land.iter().min_by_key(|p| (p.x, p.z)).unwrap();
    let (x, z) = (west.x * 16, west.z * 16);
    check(&town, [x - 100, -64, z - 100], [x + 156, 320, z + 156]);

    let small = BedrockWorld::open(&data.join("4-chunks")).unwrap();
    let land = small.chunks(Dimension::Overworld).unwrap();
    let low_x = land.iter().map(|p| p.x).min().unwrap() * 16;
    let low_z = land.iter().map(|p| p.z).min().unwrap() * 16;
    let high_x = land.iter().map(|p| p.x).max().unwrap() * 16 + 16;
    let high_z = land.iter().map(|p| p.z).max().unwrap() * 16 + 16;
    check(
        &small,
        [low_x - 5, -64, low_z - 5],
        [high_x + 5, 320, high_z + 5],
    );
    check(
        &small,
        [low_x + 3, -64, low_z + 2],
        [high_x - 2, 320, high_z - 3],
    );
}
