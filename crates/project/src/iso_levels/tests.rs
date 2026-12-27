//! On a small world of its own; needs `LUMLITH_PACKS`.

use std::path::PathBuf;

use scene::Unwatched;
use world::{
    Biomes, BlockState, Bounds, Chunk, ChunkPos, Section, SectionLayer, WorldError, WorldSource,
};

use super::*;
use crate::Folders;

/// A floor on both sides of the border between two regions, a roof over part of it, and a lamp
/// under the roof just west of the border.
struct Border;

impl WorldSource for Border {
    fn dimensions(&self) -> Vec<Dimension> {
        vec![Dimension::Overworld]
    }

    fn chunks(&self, _: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        Ok((-3..3)
            .flat_map(|x| (0..3).map(move |z| ChunkPos { x, z }))
            .collect())
    }

    fn read_chunk(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        if !self.chunks(dim)?.contains(&pos) {
            return Ok(None);
        }
        let mut indices = vec![0u16; 4096];
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    let (wx, wz) = (pos.x * 16 + x, pos.z * 16 + z);
                    let id = match y {
                        0 => 1,
                        8 if (-20..20).contains(&wx) => 1,
                        2 if (wx, wz) == (-2, 20) => 2,
                        _ => 0,
                    };
                    indices[((y << 8) | (z << 4) | x) as usize] = id;
                }
            }
        }
        let names = ["minecraft:air", "minecraft:stone", "minecraft:glowstone"];
        Ok(Some(Chunk {
            pos,
            dimension: dim,
            sections: vec![Section {
                y: 0,
                layers: vec![SectionLayer {
                    palette: names
                        .iter()
                        .map(|n| BlockState::new(*n, Vec::new()))
                        .collect(),
                    indices,
                }],
            }],
            biomes: Biomes {
                palette: vec!["minecraft:plains".to_string()],
                columns: vec![0; 256],
            },
        }))
    }

    fn bounds(&self, _: Dimension) -> Result<Option<Bounds>, WorldError> {
        Ok(Some(Bounds {
            min: ChunkPos { x: -3, z: 0 },
            max: ChunkPos { x: 2, z: 2 },
            min_y: 0,
            max_y: 16,
        }))
    }
}

fn packs() -> Option<Packs> {
    let Some(dir) = std::env::var_os("LUMLITH_PACKS") else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return None;
    };
    let folders = Folders {
        packs_dir: Some(PathBuf::from(dir)),
        ..Folders::default()
    };
    Some(folders.open_packs().unwrap())
}

fn made(packs: &Packs, x: i32) -> RegionLevels {
    let pos = RegionPos { x, z: 0 };
    region_levels(&Border, packs, Dimension::Overworld, None, pos, &Unwatched)
        .unwrap()
        .unwrap()
}

/// The byte of a cell of a region of the Overworld.
fn byte(levels: &RegionLevels, x: i32, y: i32, z: i32) -> u8 {
    let [x, z] = [
        x - levels.pos.x * REGION_SIDE,
        z - levels.pos.z * REGION_SIDE,
    ];
    let [x, y, z] = [x as usize, (y + 64) as usize, z as usize];
    let entry = levels.top[(y / BRICK * SIDE + z / BRICK) * SIDE + x / BRICK];
    if entry & UNIFORM_BIT != 0 {
        return entry as u8;
    }
    let at = ((y % BRICK) << 6) | ((z % BRICK) << 3) | (x % BRICK);
    levels.pool[entry as usize * BRICK_CELLS + at]
}

#[test]
fn the_levels_at_a_border_are_those_of_one_large_box() {
    let Some(packs) = packs() else {
        return;
    };
    let regions = [made(&packs, -1), made(&packs, 0)];
    let mut registry = Registry::new();
    let bbox = RenderBox::new(Dimension::Overworld, [-96, -64, -32], [96, 320, 64]).unwrap();
    let (scene, _) = scene::build(&Border, bbox, &mut packs.cells(&mut registry)).unwrap();
    let large = Levels::of(&scene, &registry, true, &Unwatched).unwrap();
    let (mut lamp, mut shade) = (0, 0);
    for y in -2..20 {
        for z in 0..48 {
            for x in -40..40 {
                let region = &regions[usize::from(x >= 0)];
                let found = byte(region, x, y, z);
                assert_eq!(found, large.get(x, y, z), "{x} {y} {z}");
                lamp += usize::from(x >= 0 && found & 15 > 0);
                shade += usize::from((1..8).contains(&y) && found >> 4 < 15);
            }
        }
    }
    assert!(lamp > 0, "the lamp's light does not cross the border");
    assert!(shade > 0, "the roof shades nothing");
}

#[test]
fn a_kept_file_gives_the_same_levels_only_for_the_same_world_and_cut() {
    let Some(packs) = packs() else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("lumlith-levels-{}", std::process::id()));
    let cache = |stamp: &str, cut| {
        let regions = IsoCache::new(&dir, stamp.into(), cut, iso::MARGIN);
        LevelCache::new(regions, stamp.into(), cut)
    };
    let levels = made(&packs, -1);
    let dim = Dimension::Overworld;
    cache("one", None).store(dim, &levels).unwrap();
    assert_eq!(
        cache("one", None).load(dim, levels.pos),
        Some(levels.clone())
    );
    assert_eq!(cache("two", None).load(dim, levels.pos), None);
    assert_eq!(cache("one", Some(70)).load(dim, levels.pos), None);
    assert!(dir.join("overworld").join("r.-1.0.lit").is_file());
    std::fs::remove_dir_all(dir.as_path()).unwrap();
}
