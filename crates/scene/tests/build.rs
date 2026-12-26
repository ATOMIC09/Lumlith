//! Scenes built from a hand-made world, checked cell by cell.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use blocks::{Context, ModelId};
use scene::{
    Brick, Cell, CellModel, CellModels, CellRules, RenderBox, Scene, Watch, build, build_watched,
};
use world::{
    Biomes, BlockState, Bounds, Chunk, ChunkPos, Dimension, Section, SectionLayer, WorldError,
    WorldSource,
};

/// Block kinds of the test world: 0 air, then the names below.
const NAMES: [&str; 5] = [
    "minecraft:air",
    "test:stone",
    "test:dirt",
    "test:ctx",
    "test:water",
];

/// The (layer 0, layer 1) kinds at a block. Stone below y = -8 makes uniform bricks; the rest
/// mixes layers and the block that depends on its neighbours.
fn kinds(x: i32, y: i32, z: i32) -> (usize, usize) {
    // The chunk (1, 1) is missing from the world.
    if (16..32).contains(&x) && (16..32).contains(&z) {
        return (0, 0);
    }
    if !(-32..64).contains(&y) {
        return (0, 0);
    }
    if y < -8 {
        (1, 0)
    } else if y < 0 {
        ((x * 7 + z * 3 + y).rem_euclid(5) as usize % 3, 0)
    } else if y == 0 && (x + z).rem_euclid(5) == 0 {
        (3, 0)
    } else if y == 1 && x.rem_euclid(7) == 0 && z.rem_euclid(6) == 0 {
        (0, 4)
    } else if y == 1 && x.rem_euclid(11) == 0 {
        (2, 4)
    } else if y == 2 && x.rem_euclid(9) == 0 && z.rem_euclid(4) == 0 {
        (0, 3)
    } else {
        (0, 0)
    }
}

fn state(kind: usize) -> BlockState {
    BlockState::new(NAMES[kind], vec![])
}

struct TestWorld;

impl WorldSource for TestWorld {
    fn dimensions(&self) -> Vec<Dimension> {
        vec![Dimension::Overworld]
    }

    fn chunks(&self, _: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        let mut out = Vec::new();
        for x in -1..=2 {
            for z in -1..=2 {
                if (x, z) != (1, 1) {
                    out.push(ChunkPos { x, z });
                }
            }
        }
        Ok(out)
    }

    fn read_chunk(&self, _: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        if !self.chunks(Dimension::Overworld)?.contains(&pos) {
            return Ok(None);
        }
        let mut sections = Vec::new();
        for sy in -2..4i8 {
            let mut layers = Vec::new();
            for layer in 0..2 {
                let mut indices = vec![0u16; 4096];
                for y in 0..16 {
                    for z in 0..16 {
                        for x in 0..16 {
                            let (wx, wy, wz) =
                                (pos.x * 16 + x, i32::from(sy) * 16 + y, pos.z * 16 + z);
                            let (a, b) = kinds(wx, wy, wz);
                            let kind = if layer == 0 { a } else { b };
                            indices[((y << 8) | (z << 4) | x) as usize] = kind as u16;
                        }
                    }
                }
                if layer == 1 && indices.iter().all(|&i| i == 0) {
                    continue;
                }
                layers.push(SectionLayer {
                    palette: (0..NAMES.len()).map(state).collect(),
                    indices,
                });
            }
            sections.push(Section { y: sy, layers });
        }
        Ok(Some(Chunk {
            pos,
            dimension: Dimension::Overworld,
            sections,
            biomes: Biomes {
                palette: vec!["minecraft:plains".into()],
                columns: vec![0; 256],
            },
        }))
    }

    fn bounds(&self, _: Dimension) -> Result<Option<Bounds>, WorldError> {
        Ok(None)
    }
}

/// `test:ctx` depends on which of its six neighbours have a block in layer 0.
struct Rules;

const OFFSETS: [(i32, i32, i32); 6] = [
    (1, 0, 0),
    (-1, 0, 0),
    (0, 0, 1),
    (0, 0, -1),
    (0, 1, 0),
    (0, -1, 0),
];

impl CellRules for Rules {
    fn needs_context(&self, state: &BlockState) -> bool {
        state.name == "test:ctx"
    }

    fn context<'a>(
        &self,
        _: [i32; 3],
        layer0: &BlockState,
        _layer1: Option<&BlockState>,
        lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
    ) -> Context {
        let mut mask = 0;
        if layer0.name == "test:ctx" {
            for (i, (dx, dy, dz)) in OFFSETS.iter().enumerate() {
                if lookup(*dx, *dy, *dz)[0].is_some() {
                    mask |= 1 << i;
                }
            }
        }
        Context {
            layer0: mask,
            layer1: 0,
        }
    }
}

/// What a cell is: the names of its layers and its context.
type Key = (&'static str, Option<&'static str>, Context);

/// Hands out a model id per distinct key and remembers the keys.
#[derive(Default)]
struct Models {
    ids: HashMap<Key, ModelId>,
    keys: Vec<Key>,
}

impl CellModels for Models {
    fn rules(&self) -> &dyn CellRules {
        &Rules
    }

    fn model(&mut self, l0: &BlockState, l1: Option<&BlockState>, ctx: Context) -> CellModel {
        let name = |s: &BlockState| NAMES.iter().copied().find(|n| *n == s.name).unwrap();
        let key = (name(l0), l1.map(name), ctx);
        let next = ModelId(self.keys.len() as u32 + 100);
        let id = *self.ids.entry(key).or_insert(next);
        if id == next {
            self.keys.push(key);
        }
        CellModel {
            id,
            fallback: key.0 == "test:water",
        }
    }
}

/// The key the cell at (x, y, z) must have, `None` for air.
fn expected(x: i32, y: i32, z: i32) -> Option<Key> {
    let (a, b) = kinds(x, y, z);
    if a == 0 && b == 0 {
        return None;
    }
    let (l0, l1) = if a == 0 { (b, 0) } else { (a, b) };
    let mut mask = 0;
    if l0 == 3 {
        for (i, (dx, dy, dz)) in OFFSETS.iter().enumerate() {
            if kinds(x + dx, y + dy, z + dz).0 != 0 {
                mask |= 1 << i;
            }
        }
    }
    Some((
        NAMES[l0],
        (l1 != 0).then_some(NAMES[l1]),
        Context {
            layer0: mask,
            layer1: 0,
        },
    ))
}

fn the_box() -> RenderBox {
    // Not aligned to 8 or 16, crosses chunk borders and the missing chunk.
    RenderBox::new(Dimension::Overworld, [-5, -30, -7], [37, 14, 30]).unwrap()
}

fn check_cells(scene: &Scene, models: &Models, bbox: &RenderBox) {
    for y in bbox.min[1] - 2..bbox.max[1] + 2 {
        for z in bbox.min[2] - 2..bbox.max[2] + 2 {
            for x in bbox.min[0] - 2..bbox.max[0] + 2 {
                let id = scene.cell(x, y, z);
                let want = if bbox.contains(x, y, z) {
                    expected(x, y, z)
                } else {
                    None
                };
                match want {
                    None => assert_eq!(id, 0, "({x}, {y}, {z})"),
                    Some(key) => {
                        let model = scene.model_id(id).expect("a model");
                        let got = models.keys[model.0 as usize - 100];
                        assert_eq!(got, key, "({x}, {y}, {z})");
                    }
                }
            }
        }
    }
}

#[test]
fn every_cell_matches_the_caller_model() {
    let bbox = the_box();
    let mut models = Models::default();
    let (scene, stats) = build(&TestWorld, bbox, &mut models).unwrap();
    check_cells(&scene, &models, &bbox);

    assert_eq!(scene.size(), [42, 44, 37]);
    assert_eq!(scene.grid(), [6, 6, 5]);
    // Chunks x -1..=2 and z -1..=1 cover the box and its margin; (1, 1) is missing.
    assert_eq!(stats.chunks_read, 11);
    assert_eq!(stats.chunks_missing, 1);
    assert_eq!(stats.bricks, 180);
    assert_eq!(
        stats.bricks_empty + stats.bricks_uniform + stats.bricks_stored,
        stats.bricks
    );
    assert!(stats.bricks_empty > 0 && stats.bricks_uniform > 0 && stats.bricks_stored > 0);
    assert_eq!(stats.scene_models, scene.models().len());
    assert_eq!(stats.bytes, scene.bytes());
    assert!(stats.distinct_keys >= stats.scene_models);

    // Non-air and fallback cells counted again from the cells.
    let (mut non_air, mut fallback) = (0, 0);
    for y in bbox.min[1]..bbox.max[1] {
        for z in bbox.min[2]..bbox.max[2] {
            for x in bbox.min[0]..bbox.max[0] {
                if let Some(key) = expected(x, y, z) {
                    non_air += 1;
                    fallback += u64::from(key.0 == "test:water");
                }
            }
        }
    }
    assert_eq!(stats.non_air_cells, non_air);
    assert_eq!(stats.fallback_cells, fallback);
    assert!(fallback > 0);
}

#[test]
fn bricks_agree_with_cells() {
    let bbox = the_box();
    let mut models = Models::default();
    let (scene, _) = build(&TestWorld, bbox, &mut models).unwrap();
    let grid = scene.grid();
    let (mut empty, mut uniform, mut stored) = (0, 0, 0);
    for by in 0..grid[1] {
        for bz in 0..grid[2] {
            for bx in 0..grid[0] {
                let entry = scene.top()[(by * grid[2] + bz) * grid[0] + bx];
                match scene.brick(bx, by, bz) {
                    Brick::Empty => {
                        assert_eq!(entry, 0);
                        empty += 1;
                    }
                    Brick::Uniform(id) => {
                        assert_eq!(entry, scene::UNIFORM_BIT | u32::from(id));
                        assert_ne!(id, 0);
                        uniform += 1;
                    }
                    Brick::Stored(ids) => {
                        assert_eq!(ids.len(), 512);
                        assert!(ids.iter().any(|&i| i != ids[0]));
                        let (x, y, z) = (
                            bbox.min[0] + 8 * bx as i32,
                            bbox.min[1] + 8 * by as i32,
                            bbox.min[2] + 8 * bz as i32,
                        );
                        for i in 0..512 {
                            let (lx, ly, lz) = (i & 7, i >> 6, (i >> 3) & 7);
                            let (cx, cy, cz) = (x + lx, y + ly, z + lz);
                            assert_eq!(ids[i as usize], scene.cell(cx, cy, cz));
                        }
                        stored += 1;
                    }
                }
            }
        }
    }
    assert!(empty > 0 && uniform > 0 && stored > 0);
    // Stored bricks fill the pool exactly, in grid order.
    assert_eq!(scene.pool().len(), stored * 512);
    let mut next = 1;
    for &entry in scene.top() {
        if entry != 0 && entry & scene::UNIFORM_BIT == 0 {
            assert_eq!(entry, next);
            next += 1;
        }
    }
    assert_eq!(scene.brick(grid[0], 0, 0), Brick::Empty);
}

#[test]
fn aligned_boxes_give_uniform_and_empty_bricks() {
    let d = Dimension::Overworld;
    // y -24..-8 is stone everywhere in chunks 0 and 1 (x), 0 (z).
    let stone = RenderBox::new(d, [0, -24, 0], [16, -8, 16]).unwrap();
    let (scene, stats) = build(&TestWorld, stone, &mut Models::default()).unwrap();
    assert_eq!(
        (
            stats.bricks,
            stats.bricks_uniform,
            stats.bricks_empty,
            stats.bricks_stored
        ),
        (8, 8, 0, 0)
    );
    assert!(scene.pool().is_empty());
    assert_eq!(stats.non_air_cells, 16 * 16 * 16);
    assert_eq!(scene.cell(3, -20, 9), scene.cell(15, -9, 0));
    assert_ne!(scene.cell(3, -20, 9), 0);

    // High above the ground there is only air.
    let sky = RenderBox::new(d, [0, 10, 0], [16, 26, 16]).unwrap();
    let (scene, stats) = build(&TestWorld, sky, &mut Models::default()).unwrap();
    assert_eq!((stats.bricks, stats.bricks_empty), (8, 8));
    assert_eq!(stats.non_air_cells, 0);
    assert!(scene.models().is_empty());
    assert_eq!(scene.model_id(0), None);
    assert_eq!(scene.model_id(1), None);
}

#[test]
fn a_box_outside_the_world_is_air() {
    let far = RenderBox::new(Dimension::Overworld, [1000, 0, 1000], [1011, 11, 1011]).unwrap();
    let (scene, stats) = build(&TestWorld, far, &mut Models::default()).unwrap();
    assert_eq!(stats.chunks_read, 0);
    assert_eq!(stats.non_air_cells, 0);
    assert_eq!(stats.bricks_empty, stats.bricks);
    assert_eq!(scene.cell(1005, 5, 1005), 0);
}

fn build_with_threads(threads: usize) -> (Scene, Vec<Key>) {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap();
    pool.install(|| {
        let mut models = Models::default();
        let (scene, _) = build(&TestWorld, the_box(), &mut models).unwrap();
        (scene, models.keys)
    })
}

#[test]
fn same_bytes_for_any_thread_count() {
    let (one, keys_one) = build_with_threads(1);
    let (four, keys_four) = build_with_threads(4);
    assert_eq!(one, four);
    assert_eq!(one.checksum(), four.checksum());
    assert_eq!(keys_one, keys_four);
    // Building again gives the same checksum, and a different box a different one.
    let (again, _) = build_with_threads(3);
    assert_eq!(one.checksum(), again.checksum());
    let other = RenderBox::new(Dimension::Overworld, [-5, -30, -7], [37, 14, 31]).unwrap();
    let (scene, _) = build(&TestWorld, other, &mut Models::default()).unwrap();
    assert_ne!(scene.checksum(), one.checksum());
}

#[test]
fn an_empty_box_is_refused() {
    assert!(RenderBox::new(Dimension::Overworld, [0, 0, 0], [0, 5, 5]).is_err());
}

/// Records every report and cancels once it has been asked `after` times.
struct Counter {
    after: usize,
    asked: AtomicUsize,
    reports: Mutex<Vec<(u64, u64)>>,
}

impl Counter {
    fn new(after: usize) -> Counter {
        Counter {
            after,
            asked: AtomicUsize::new(0),
            reports: Mutex::default(),
        }
    }
}

impl Watch for Counter {
    fn progress(&self, done: u64, total: u64) {
        self.reports.lock().unwrap().push((done, total));
    }

    fn cancelled(&self) -> bool {
        self.asked.fetch_add(1, Ordering::Relaxed) >= self.after
    }
}

#[test]
fn a_watched_build_equals_the_plain_one_and_counts_to_its_total() {
    let mut plain_models = Models::default();
    let (plain, plain_stats) = build(&TestWorld, the_box(), &mut plain_models).unwrap();
    let watch = Counter::new(usize::MAX);
    let mut models = Models::default();
    let (scene, stats) = build_watched(&TestWorld, the_box(), &mut models, &watch)
        .unwrap()
        .unwrap();
    assert_eq!(scene, plain);
    assert_eq!(models.keys, plain_models.keys);
    assert_eq!(stats.non_air_cells, plain_stats.non_air_cells);
    let reports = watch.reports.into_inner().unwrap();
    let total = reports[0].1;
    assert!(total > 0);
    assert!(reports.iter().all(|&(done, t)| t == total && done <= total));
    assert_eq!(reports.iter().map(|r| r.0).max(), Some(total));
}

#[test]
fn a_cancel_at_any_question_gives_none() {
    // Every question of a whole build: the chunk reads come first, then the store, the passes
    // and the assembly.
    let watch = Counter::new(usize::MAX);
    build_watched(&TestWorld, the_box(), &mut Models::default(), &watch).unwrap();
    let questions = watch.asked.into_inner();
    let chunks = TestWorld.chunks(Dimension::Overworld).unwrap().len();
    assert!(questions > 3 * chunks);
    for after in 0..questions {
        let watch = Counter::new(after);
        let built = build_watched(&TestWorld, the_box(), &mut Models::default(), &watch).unwrap();
        assert!(built.is_none(), "cancel after {after} of {questions}");
        let reports = watch.reports.into_inner().unwrap();
        assert!(reports.iter().all(|&(done, total)| done <= total));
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
            biomes: Biomes {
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

/// Remembers the context of every model it hands out.
#[derive(Default)]
struct PlacedModels(Vec<Context>);

impl CellModels for PlacedModels {
    fn rules(&self) -> &dyn CellRules {
        &Placed
    }

    fn model(&mut self, _: &BlockState, _: Option<&BlockState>, ctx: Context) -> CellModel {
        let id = ModelId(self.0.len() as u32);
        self.0.push(ctx);
        CellModel {
            id,
            fallback: false,
        }
    }
}

#[test]
fn the_rules_are_told_the_position_of_the_cell() {
    let bbox = RenderBox::new(Dimension::Overworld, [-16, -16, -16], [0, 0, 0]).unwrap();
    let mut models = PlacedModels::default();
    let (scene, _) = build(&Lone, bbox, &mut models).unwrap();
    for [x, y, z] in SPOTS {
        let model = scene.model_id(scene.cell(x, y, z)).expect("a model");
        let ctx = models.0[model.0 as usize];
        assert_eq!(ctx.layer0, place_code([x, y, z]), "({x}, {y}, {z})");
    }
}
