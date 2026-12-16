//! A scene of 4-chunks against the chunks themselves (needs `CHUNKRAY_DATA`).

use std::collections::HashMap;
use std::path::PathBuf;

use bedrock::BedrockWorld;
use bedrock::scene_cells::BedrockRules;
use blocks::{Context, ModelId};
use scene::{CellModel, CellModels, CellRules, RenderBox, build};
use world::{BlockState, ChunkPos, Dimension, WorldSource};

/// The layer states and context behind a model id, recorded as the scene asks for them.
struct Recorder {
    rules: BedrockRules,
    ids: HashMap<(BlockState, Option<BlockState>, Context), ModelId>,
    keys: Vec<(BlockState, Option<BlockState>, Context)>,
}

impl CellModels for Recorder {
    fn rules(&self) -> &dyn CellRules {
        &self.rules
    }

    fn model(&mut self, l0: &BlockState, l1: Option<&BlockState>, ctx: Context) -> CellModel {
        let key = (l0.clone(), l1.cloned(), ctx);
        let next = ModelId(self.keys.len() as u32);
        let id = *self.ids.entry(key.clone()).or_insert(next);
        if id == next {
            self.keys.push(key);
        }
        CellModel {
            id,
            fallback: false,
        }
    }
}

/// A fixed-seed generator (xorshift64).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + (self.next() % (hi - lo) as u64) as i32
    }
}

#[test]
fn four_chunks_cells_match_read_chunk() {
    let Some(data) = std::env::var_os("CHUNKRAY_DATA").map(PathBuf::from) else {
        eprintln!("CHUNKRAY_DATA is not set; skipping");
        return;
    };
    let world = BedrockWorld::open(&data.join("4-chunks")).unwrap();
    let bbox = RenderBox::new(Dimension::Overworld, [-128, -64, -128], [240, -16, 352]).unwrap();
    let mut recorder = Recorder {
        rules: BedrockRules::default(),
        ids: HashMap::new(),
        keys: Vec::new(),
    };
    let (scene, stats) = build(&world, bbox, &mut recorder).unwrap();
    assert_eq!(stats.non_air_cells, 394_024);

    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut checked_solid = 0;
    for _ in 0..20_000 {
        let (x, y, z) = (
            rng.range(bbox.min[0], bbox.max[0]),
            rng.range(bbox.min[1], bbox.max[1]),
            rng.range(bbox.min[2], bbox.max[2]),
        );
        let pos = ChunkPos {
            x: x.div_euclid(16),
            z: z.div_euclid(16),
        };
        let (lx, lz) = (x.rem_euclid(16) as usize, z.rem_euclid(16) as usize);
        let (mut l0, mut l1) = match world.read_chunk(bbox.dim, pos).unwrap() {
            Some(chunk) => (
                chunk.block(0, lx, y, lz).cloned(),
                chunk.block(1, lx, y, lz).cloned(),
            ),
            None => (None, None),
        };
        // A cell with only layer 1 is drawn as layer 0.
        if l0.is_none() {
            l0 = l1.take();
        }
        let id = scene.cell(x, y, z);
        match l0 {
            None => assert_eq!(id, 0, "({x}, {y}, {z})"),
            Some(l0) => {
                checked_solid += 1;
                let model = scene.model_id(id).expect("a model");
                let (s0, s1, _) = &recorder.keys[model.0 as usize];
                assert_eq!(s0, &l0, "({x}, {y}, {z})");
                assert_eq!(s1, &l1, "({x}, {y}, {z})");
            }
        }
    }
    assert!(checked_solid > 500, "{checked_solid}");
}
