//! Regions of the made-up world: against fresh scenes, through files and back.

use blocks::surface::TintColours;
use blocks::{Context, Face, Family, Material, Model, ModelFace, Opacity, Registry};
use map::{BiomeGrid, BiomeSource, NO_BIOME, open, seal};
use scene::{Cell, CellModel, CellModels, CellRules, RenderBox, Scene};
use world::{
    BlockState, Bounds, Chunk, ChunkPos, Dimension, RegionPos, Section, SectionLayer,
    SyntheticWorld, WorldError, WorldSource,
};

use crate::*;

/// The synthetic world is air above this, so a cut here keeps the tests small.
const CUT: i32 = 95;

/// Grass changes with its neighbours, so that the palettes hold contexts.
struct Rules;

impl CellRules for Rules {
    fn needs_context(&self, state: &BlockState) -> bool {
        state.name.contains("grass")
    }

    fn context<'a>(
        &self,
        _: [i32; 3],
        _: &BlockState,
        _: Option<&BlockState>,
        lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
    ) -> Context {
        let east = u32::from(lookup(1, 0, 0)[0].is_some());
        let south = u32::from(lookup(0, 0, 1)[0].is_some());
        Context {
            layer0: east + 2 * south,
            layer1: 0,
        }
    }
}

fn build_model(state: &BlockState) -> (Family, Model) {
    let thin = state.name.contains("fence") || state.name.contains("water");
    let faces = Face::ALL.map(|_| ModelFace::new("stone"));
    let opacity = if thin {
        Opacity::Blend
    } else {
        Opacity::Opaque
    };
    (Family::Cube, Model::cube(faces, Material::plain(opacity)))
}

struct Cells {
    rules: Rules,
    registry: Registry,
}

impl Cells {
    fn new() -> Cells {
        Cells {
            rules: Rules,
            registry: Registry::new(),
        }
    }
}

impl CellModels for Cells {
    fn rules(&self) -> &dyn CellRules {
        &self.rules
    }

    fn model(&mut self, l0: &BlockState, l1: Option<&BlockState>, ctx: Context) -> CellModel {
        let id = self.registry.cell_in(l0, l1, ctx, |s, _| build_model(s));
        CellModel {
            id,
            fallback: false,
        }
    }
}

/// Every chunk has its own biome id.
struct Biomes;

struct Single(i32);

impl BiomeGrid for Single {
    fn id_at(&self, _: usize, _: i32, _: usize) -> Option<i32> {
        Some(self.0)
    }
}

fn biome_of(x: i32, z: i32) -> u16 {
    (((x >> 4) & 3) * 4 + ((z >> 4) & 3) + 1) as u16
}

impl BiomeSource for Biomes {
    fn chunk_biomes(
        &self,
        _: Dimension,
        pos: ChunkPos,
    ) -> Result<Option<Box<dyn BiomeGrid>>, WorldError> {
        let id = i32::from(biome_of(pos.x * 16, pos.z * 16));
        Ok(Some(Box::new(Single(id))))
    }
}

/// The source with every list in another order: the chunks, and each layer's palette.
struct Shuffled<'a>(&'a dyn WorldSource);

impl WorldSource for Shuffled<'_> {
    fn dimensions(&self) -> Vec<Dimension> {
        self.0.dimensions()
    }

    fn chunks(&self, dim: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        let mut chunks = self.0.chunks(dim)?;
        chunks.reverse();
        Ok(chunks)
    }

    fn read_chunk(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        let mut chunk = self.0.read_chunk(dim, pos)?;
        for layer in chunk
            .iter_mut()
            .flat_map(|c| &mut c.sections)
            .flat_map(|s| &mut s.layers)
        {
            layer.palette.reverse();
            let last = layer.palette.len() as u16 - 1;
            for i in &mut layer.indices {
                *i = last - *i;
            }
        }
        Ok(chunk)
    }

    fn bounds(&self, dim: Dimension) -> Result<Option<Bounds>, WorldError> {
        self.0.bounds(dim)
    }
}

fn world() -> SyntheticWorld {
    SyntheticWorld::from_spec("synthetic:demo").unwrap()
}

fn scan(source: &dyn WorldSource, x: i32, z: i32) -> Region {
    let mut cells = Cells::new();
    let mut look = |l0: &BlockState, l1: Option<&BlockState>, ctx| {
        let model = cells.model(l0, l1, ctx).id;
        Seen {
            model,
            occluding: is_occluding(cells.registry.get(model)),
        }
    };
    let params = ScanParams {
        dim: Dimension::Overworld,
        region: RegionPos { x, z },
        cut: Some(CUT),
        margin: MARGIN,
    };
    let (region, _) = scan_region(source, &Rules, &mut look, Some(&Biomes), params).unwrap();
    region
}

/// The region's box built afresh and its hidden bricks covered, as `iso-check` does it.
fn fresh(
    source: &dyn WorldSource,
    region: &Region,
    cells: &mut Cells,
    cover: blocks::ModelId,
) -> Scene {
    let b = region.bbox();
    let around = RenderBox::new(
        b.dim,
        [b.min[0] - MARGIN, b.min[1], b.min[2] - MARGIN],
        [b.max[0] + MARGIN, b.max[1], b.max[2] + MARGIN],
    )
    .unwrap();
    let (around, _) = scene::build(source, around, cells).unwrap();
    let (full, _) = scene::build(source, b, cells).unwrap();
    let first = MARGIN as usize / 8;
    let keep = visible_bricks(&around, &occluding_ids(&around, &cells.registry))
        .crop([first, 0, first], full.grid());
    let [gx, gy, gz] = full.grid();
    assert_eq!(region.counts().hidden as usize, gx * gy * gz - keep.count());
    hide_bricks(&full, &keep, cover).unwrap()
}

#[test]
fn regions_across_borders_equal_fresh_scenes() {
    let w = world();
    let mut cells = Cells::new();
    let cover = cover_model(&mut cells.registry);
    let mut regions = Vec::new();
    let mut whole = Vec::new();
    for (x, z) in [(-1, -1), (0, -1), (-1, 0), (0, 0)] {
        let region = scan(&w, x, z);
        assert_eq!(region.counts().chunks, 4);
        assert!(region.counts().kept > 0 && region.counts().hidden > 0);
        assert!(!region.palette().is_empty());
        let loaded = region.scene(&mut cells, cover).unwrap();
        let expected = fresh(&w, &region, &mut cells, cover);
        assert_eq!(loaded.grid(), expected.grid());
        // The scene ids may differ; the model of every cell may not.
        for (a, b) in loaded.top().iter().zip(expected.top()) {
            assert_eq!(*a == 0, *b == 0);
            assert_eq!(a & scene::UNIFORM_BIT, b & scene::UNIFORM_BIT);
        }
        let ids = |s: &Scene| -> Vec<_> {
            let models: Vec<_> = (0..=s.models().len() as u16)
                .map(|i| s.model_id(i))
                .collect();
            let [gx, gy, gz] = s.grid();
            let mut out = Vec::new();
            for y in 0..gy {
                for z in 0..gz {
                    for x in 0..gx {
                        match s.brick(x, y, z) {
                            scene::Brick::Empty => out.push(None),
                            scene::Brick::Uniform(i) => out.push(models[usize::from(i)]),
                            scene::Brick::Stored(c) => {
                                out.extend(c.iter().map(|&i| models[usize::from(i)]))
                            }
                        }
                    }
                }
            }
            out
        };
        assert!(ids(&loaded) == ids(&expected), "region {x} {z}");
        regions.push(region);
        whole.push(expected);
    }

    // A box across both borders takes each cell from its own region.
    let bbox = RenderBox::new(Dimension::Overworld, [-40, -64, -40], [40, CUT + 1, 40]).unwrap();
    let joined = scene_of(&regions, bbox, &mut cells, cover).unwrap();
    for x in -40..40 {
        for z in -40..40 {
            let at = usize::from(x >= 0) + 2 * usize::from(z >= 0);
            for y in (-64..=CUT).step_by(3) {
                let a = joined.model_id(joined.cell(x, y, z));
                let b = whole[at].model_id(whole[at].cell(x, y, z));
                assert_eq!(a, b, "{x} {y} {z}");
            }
        }
    }

    // Biomes: of the column's chunk where there are blocks, none elsewhere, in the margin too.
    let first = &regions[0];
    assert_eq!(first.biome(-1, -1), Some(biome_of(-1, -1)));
    assert_eq!(first.biome(1, 1), Some(biome_of(1, 1)));
    assert_eq!(first.biome(-100, -100), Some(NO_BIOME));
    assert_eq!(first.biome(2, 0), None);
    let colours = |id: u16| {
        Some(TintColours {
            grass: [id as u8 * 10, 0, 0],
            ..TintColours::default()
        })
    };
    let tints = column_tints(&regions, bbox, colours, &TintColours::default());
    assert_eq!((tints.width, tints.depth), (80, 80));
    let joined_red = tints.at(8, 8).unwrap().grass[0];
    assert_eq!(joined_red, biome_of(8, 8) as u8 * 10);
}

#[test]
fn files_round_trip_and_do_not_depend_on_the_order() {
    let w = world();
    let region = scan(&w, -1, 0);
    let bytes = encode(&region, b"stamp");
    assert_eq!(decode(&bytes, b"stamp", Some(CUT), MARGIN).unwrap(), region);
    let other = scan(&Shuffled(&w), -1, 0);
    assert_eq!(other, region);
    assert_eq!(encode(&other, b"stamp"), bytes);
}

#[test]
fn damaged_and_foreign_files_are_refused() {
    let region = scan(&world(), 0, 0);
    let bytes = encode(&region, b"stamp");
    let refused = |b: &[u8]| decode(b, b"stamp", Some(CUT), MARGIN).is_err();
    assert!(!refused(&bytes));
    for at in [0, 6, 10, 20, bytes.len() / 2, bytes.len() - 1] {
        let mut flipped = bytes.clone();
        flipped[at] ^= 1;
        assert!(refused(&flipped), "byte {at}");
    }
    for len in [0, 5, 19, 40, bytes.len() / 2, bytes.len() - 1] {
        assert!(refused(&bytes[..len]), "cut to {len}");
    }
    let mut newer = bytes.clone();
    newer[6..10].copy_from_slice(&(FORMAT_VERSION + 1).to_le_bytes());
    assert!(refused(&newer));
    assert!(decode(&bytes, b"other", Some(CUT), MARGIN).is_err());
    assert!(decode(&bytes, b"stamp", None, MARGIN).is_err());
    assert!(decode(&bytes, b"stamp", Some(CUT - 1), MARGIN).is_err());
    assert!(decode(&bytes, b"stamp", Some(CUT), 0).is_err());

    // A sound container around a payload that does not parse.
    let tag = &bytes[10..19];
    let payload = open(&bytes, b"LLISO\0", FORMAT_VERSION, tag, b"stamp").unwrap();
    for len in [0, 1, 9, 14, 30, payload.len() / 2, payload.len() - 1] {
        let file = seal(
            b"LLISO\0",
            FORMAT_VERSION,
            tag,
            b"stamp",
            &payload[..len],
            1,
        );
        assert!(refused(&file), "payload cut to {len}");
    }
    for at in [0, 1, 4, 9, 14, 15, 16] {
        let mut bad = payload.clone();
        bad[at] = 0xff;
        let file = seal(b"LLISO\0", FORMAT_VERSION, tag, b"stamp", &bad, 1);
        // Refused or read as something else; never a panic.
        let _ = decode(&file, b"stamp", Some(CUT), MARGIN);
    }
}

#[test]
fn the_cache_stores_and_loads() {
    let dir = std::env::temp_dir().join(format!("lumlith-isocache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let region = scan(&world(), 0, -1);
    let cache = IsoCache::new(&dir, b"one".to_vec(), Some(CUT), MARGIN);
    let at = region.pos();
    assert!(cache.load(Dimension::Overworld, at).is_none());
    let size = cache.store(&region).unwrap();
    let (loaded, bytes) = cache.load(Dimension::Overworld, at).unwrap();
    assert_eq!((loaded, bytes), (region.clone(), size));
    let files: Vec<_> = std::fs::read_dir(dir.join("overworld-top95"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(files, ["r.0.-1.iso"]);
    let other = IsoCache::new(&dir, b"two".to_vec(), Some(CUT), MARGIN);
    assert!(other.load(Dimension::Overworld, at).is_none());
    // A file under another region's name is not taken for it.
    let moved = RegionPos { x: 3, z: 3 };
    std::fs::copy(
        cache.path(Dimension::Overworld, at),
        cache.path(Dimension::Overworld, moved),
    )
    .unwrap();
    assert!(cache.load(Dimension::Overworld, moved).is_none());
    let uncut = IsoCache::new(&dir, b"one".to_vec(), None, MARGIN);
    assert!(uncut.store(&region).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_region_of_one_side_keeps_part_of_the_whole_and_has_no_file() {
    let w = world();
    let whole = scan(&w, 0, 0);
    assert!(whole.is_complete());
    let dir = std::env::temp_dir().join("lumlith-iso-one-side-test");
    let cache = IsoCache::new(&dir, vec![1], Some(CUT), MARGIN);
    for direction in DIRECTIONS {
        let mut cells = Cells::new();
        let mut look = |l0: &BlockState, l1: Option<&BlockState>, ctx| {
            let model = cells.model(l0, l1, ctx).id;
            Seen {
                model,
                occluding: is_occluding(cells.registry.get(model)),
            }
        };
        let params = ScanParams {
            dim: Dimension::Overworld,
            region: RegionPos { x: 0, z: 0 },
            cut: Some(CUT),
            margin: MARGIN,
        };
        let one = [direction];
        let (part, _) =
            scan_region_while(&w, &Rules, &mut look, Some(&Biomes), params, &one, &|| true)
                .unwrap();
        assert_eq!(part.sides(), direction.bit());
        assert!(!part.is_complete());
        assert!(cache.store(&part).is_err());
        let [gx, gy, gz] = part.grid();
        let mut seen = 0;
        for y in 0..gy {
            for z in 0..gz {
                for x in 0..gx {
                    if matches!(
                        part.brick(x, y, z),
                        RegionBrick::Uniform(_) | RegionBrick::Stored(_)
                    ) {
                        seen += 1;
                        assert_ne!(whole.brick(x, y, z), RegionBrick::Hidden);
                    }
                }
            }
        }
        assert!(seen > 0);
    }
}

/// The position of a cell as a number, for negative places too.
fn place_code([x, y, z]: [i32; 3]) -> u32 {
    (x + 512) as u32 | ((y + 512) as u32) << 10 | ((z + 512) as u32) << 20
}

/// Lone blocks in the chunk (-1, -1), below y 0, each in a column of its own.
const SPOTS: [[i32; 3]; 4] = [[-1, -1, -1], [-16, -16, -16], [-5, -3, -9], [-3, -12, -12]];

/// The world of [`SPOTS`].
struct Lone;

impl WorldSource for Lone {
    fn dimensions(&self) -> Vec<Dimension> {
        vec![Dimension::Overworld]
    }

    fn chunks(&self, _: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        Ok(vec![ChunkPos { x: -1, z: -1 }])
    }

    fn read_chunk(&self, _: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        if pos != (ChunkPos { x: -1, z: -1 }) {
            return Ok(None);
        }
        let mut indices = vec![0u16; 4096];
        for [x, y, z] in SPOTS {
            indices[(((y & 15) << 8) | ((z & 15) << 4) | (x & 15)) as usize] = 1;
        }
        let palette = ["minecraft:air", "minecraft:stone"]
            .map(|n| BlockState::new(n, vec![]))
            .to_vec();
        Ok(Some(Chunk {
            pos,
            dimension: Dimension::Overworld,
            sections: vec![Section {
                y: -1,
                layers: vec![SectionLayer { palette, indices }],
            }],
            biomes: world::Biomes {
                palette: vec!["minecraft:plains".into()],
                columns: vec![0; 256],
            },
        }))
    }

    fn bounds(&self, _: Dimension) -> Result<Option<Bounds>, WorldError> {
        Ok(None)
    }
}

/// Writes the position of the cell into its context.
struct Placed;

impl CellRules for Placed {
    fn needs_context(&self, _: &BlockState) -> bool {
        true
    }

    fn context<'a>(
        &self,
        pos: [i32; 3],
        _: &BlockState,
        _: Option<&BlockState>,
        _: &dyn Fn(i32, i32, i32) -> Cell<'a>,
    ) -> Context {
        Context {
            layer0: place_code(pos),
            layer1: 0,
        }
    }
}

#[test]
fn the_rules_are_told_the_position_of_the_cell() {
    let mut cells = Cells::new();
    let mut look = |l0: &BlockState, l1: Option<&BlockState>, ctx| {
        let model = cells.model(l0, l1, ctx).id;
        Seen {
            model,
            occluding: is_occluding(cells.registry.get(model)),
        }
    };
    let params = ScanParams {
        dim: Dimension::Overworld,
        region: RegionPos { x: -1, z: -1 },
        cut: Some(CUT),
        margin: MARGIN,
    };
    let (region, _) = scan_region(&Lone, &Placed, &mut look, None, params).unwrap();
    let mut got: Vec<u32> = region
        .palette()
        .iter()
        .filter(|e| e.layer0.name == "minecraft:stone")
        .map(|e| e.ctx.layer0)
        .collect();
    got.sort_unstable();
    let mut want = SPOTS.map(place_code).to_vec();
    want.sort_unstable();
    assert_eq!(got, want);
}
