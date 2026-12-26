//! For the views that read block states only: what block entities hold goes into the states, as
//! properties of our own. The chests of a large chest get `lumlith:half`, which says which half
//! they are; what other blocks and armor stands show goes in as [`view_data`] says.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use world::{
    BlockState, Bounds, Chunk, ChunkPos, Dimension, PropValue, Section, SectionLayer, WorldError,
    WorldSource,
};

use crate::BedrockWorld;
use crate::details::{self, chest::left_half, chest::pairs};
use crate::entities::{ArmorStand, BlockBox, BlockEntity};
use crate::maps;
use crate::models::is_double_chest;
use crate::packs::PackStack;
use crate::view_data::{self, Source};

/// The name of the property. It is never in a world's own states.
pub const HALF: &str = "lumlith:half";
/// The value of [`HALF`] for the half a viewer in front sees on the left.
pub const LEFT: &str = "left";
const RIGHT: &str = "right";

/// Where the block entities of a chunk come from.
pub trait ChunkEntities: Sync + Send {
    /// The block entities whose block is in the chunk at `pos`.
    fn block_entities_of(&self, dim: Dimension, pos: ChunkPos) -> Vec<BlockEntity>;

    /// The armor stands that belong to the chunk at `pos`; they may stand just past its edge.
    fn armor_stands_of(&self, _dim: Dimension, _pos: ChunkPos) -> Vec<ArmorStand> {
        Vec::new()
    }

    /// The image name of the picture of a map, by its id.
    fn map_image(&self, _id: i64) -> Option<String> {
        None
    }
}

impl ChunkEntities for BedrockWorld {
    fn block_entities_of(&self, dim: Dimension, pos: ChunkPos) -> Vec<BlockEntity> {
        self.chunk_block_entities(dim, pos)
    }

    fn armor_stands_of(&self, dim: Dimension, pos: ChunkPos) -> Vec<ArmorStand> {
        self.chunk_armor_stands(dim, pos)
    }

    fn map_image(&self, id: i64) -> Option<String> {
        maps::map_image_name(self, id)
    }
}

/// The armor stands of chunks.
type Listed = HashMap<(Dimension, ChunkPos), Arc<Vec<ArmorStand>>>;

/// A world whose blocks carry what their block entities add; everything else is as in the world.
pub struct ViewSource<'a> {
    world: &'a dyn WorldSource,
    entities: Option<&'a dyn ChunkEntities>,
    /// The packs armor stands are built from; without them none are shown.
    stands: Option<&'a PackStack>,
    /// The stands of the chunks asked so far: each is asked for by its neighbours too.
    listed: Mutex<Listed>,
}

/// How far (in blocks) from a chunk the foot of an armor stand may be for it to reach in; the
/// 3D scene takes the same around its box.
const STAND_REACH: i32 = 2;

impl<'a> ViewSource<'a> {
    /// `world` with what `entities` tell; unchanged without them.
    pub fn new(world: &'a dyn WorldSource, entities: Option<&'a dyn ChunkEntities>) -> Self {
        ViewSource {
            world,
            entities,
            stands: None,
            listed: Mutex::default(),
        }
    }

    /// Also shows armor stands, built from `stack`.
    pub fn with_stands(mut self, stack: &'a PackStack) -> Self {
        self.stands = Some(stack);
        self
    }

    /// The stands near enough to the chunk at `pos` to reach into it, in the order of the 3D
    /// scene.
    fn stands_near(
        &self,
        entities: &dyn ChunkEntities,
        dim: Dimension,
        pos: ChunkPos,
    ) -> Vec<ArmorStand> {
        let low = [pos.x * 16 - STAND_REACH, pos.z * 16 - STAND_REACH];
        let near = BlockBox {
            min: [low[0], i32::MIN, low[1]],
            max: [
                low[0] + 16 + 2 * STAND_REACH,
                i32::MAX,
                low[1] + 16 + 2 * STAND_REACH,
            ],
        };
        let mut out = Vec::new();
        for x in pos.x - 1..=pos.x + 1 {
            for z in pos.z - 1..=pos.z + 1 {
                let key = (dim, ChunkPos { x, z });
                let listed = || self.listed.lock().unwrap_or_else(PoisonError::into_inner);
                let known = listed().get(&key).cloned();
                let stands = known.unwrap_or_else(|| {
                    let read = Arc::new(entities.armor_stands_of(dim, key.1));
                    listed().insert(key, Arc::clone(&read));
                    read
                });
                let here = stands
                    .iter()
                    .filter(|s| near.contains(s.pos.map(|v| v.floor() as i32)));
                out.extend(here.cloned());
            }
        }
        out.sort_by(|a, b| {
            let [a, b] = [a, b].map(|s| [s.pos[0], s.pos[2], s.pos[1]]);
            a[0].total_cmp(&b[0])
                .then(a[1].total_cmp(&b[1]))
                .then(a[2].total_cmp(&b[2]))
        });
        // A stand listed by two chunks.
        out.dedup();
        out
    }
}

/// A block of the chunk that its block entity may add to.
struct Cell {
    section: usize,
    layer: usize,
    index: usize,
    pos: [i32; 3],
}

fn is_chest(state: &BlockState) -> bool {
    let name = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
    is_double_chest(name)
}

/// The blocks of `chunk` whose state `wanted` picks.
fn cells_of(chunk: &Chunk, wanted: fn(&BlockState) -> bool) -> Vec<Cell> {
    let mut out = Vec::new();
    for (s, section) in chunk.sections.iter().enumerate() {
        for (l, layer) in section.layers.iter().enumerate() {
            // Most sections hold no such block, which the palette tells at once.
            if !layer.palette.iter().any(wanted) {
                continue;
            }
            let wanted: Vec<bool> = layer.palette.iter().map(wanted).collect();
            for index in 0..4096 {
                let entry = layer.indices.get(index).map_or(0, |&i| usize::from(i));
                if wanted[entry] {
                    let local = [index & 15, index >> 8, (index >> 4) & 15].map(|v| v as i32);
                    out.push(Cell {
                        section: s,
                        layer: l,
                        index,
                        pos: [
                            chunk.pos.x * 16 + local[0],
                            i32::from(section.y) * 16 + local[1],
                            chunk.pos.z * 16 + local[2],
                        ],
                    });
                }
            }
        }
    }
    out
}

/// The states of both layers at a block of `chunk`.
fn states_at(chunk: &Chunk, pos: [i32; 3]) -> Vec<BlockState> {
    let (x, z) = (
        pos[0].rem_euclid(16) as usize,
        pos[2].rem_euclid(16) as usize,
    );
    (0..2)
        .filter_map(|layer| chunk.block(layer, x, pos[1], z).cloned())
        .collect()
}

/// The chunks beside `pos`'s own that touch its block.
fn beside(pos: [i32; 3]) -> impl Iterator<Item = ChunkPos> {
    let (cx, cz) = (pos[0] >> 4, pos[2] >> 4);
    [[-1, 0], [1, 0], [0, -1], [0, 1]]
        .into_iter()
        .map(move |[dx, dz]| ((pos[0] + dx) >> 4, (pos[2] + dz) >> 4))
        .filter(move |&at| at != (cx, cz))
        .map(|(x, z)| ChunkPos { x, z })
}

/// The position in a section's layers of a block of `chunk`.
fn index_of(pos: [i32; 3]) -> usize {
    let [x, y, z] = pos.map(|v| v.rem_euclid(16) as usize);
    (y << 8) | (z << 4) | x
}

/// Puts the block at `index` of `layer` into `state`.
fn put(layer: &mut SectionLayer, index: usize, state: BlockState) {
    if layer.indices.is_empty() {
        layer.indices = vec![0; 4096];
    }
    let at = layer.palette.iter().position(|s| *s == state);
    let at = at.unwrap_or_else(|| {
        layer.palette.push(state);
        layer.palette.len() - 1
    });
    layer.indices[index] = at as u16;
}

/// `state` with a property of our own added.
fn with(state: &BlockState, name: &str, value: String) -> BlockState {
    let mut properties = state.properties.clone();
    properties.push((name.to_string(), PropValue::Str(value)));
    BlockState::new(state.name.clone(), properties)
}

/// Adds `value` to the block of `cell`.
fn mark_cell(chunk: &mut Chunk, cell: &Cell, name: &str, value: String) {
    let layer = &mut chunk.sections[cell.section].layers[cell.layer];
    let entry = layer.indices.get(cell.index).map_or(0, |&i| usize::from(i));
    let state = with(&layer.palette[entry], name, value);
    put(layer, cell.index, state);
}

/// Tells the cell at `pos` of `chunk` that parts of `sources` reach into it. An air cell gets a
/// state of our own.
fn mark_reach(chunk: &mut Chunk, pos: [i32; 3], sources: &[Source]) {
    let y = pos[1].div_euclid(16);
    let Ok(y) = i8::try_from(y) else {
        return;
    };
    let air = || SectionLayer {
        palette: vec![BlockState::new("minecraft:air", vec![])],
        indices: Vec::new(),
    };
    let at = chunk.sections.iter().position(|s| s.y == y);
    let at = at.unwrap_or_else(|| {
        let at = chunk.sections.partition_point(|s| s.y < y);
        let layers = vec![air()];
        chunk.sections.insert(at, Section { y, layers });
        at
    });
    let section = &mut chunk.sections[at];
    if section.layers.is_empty() {
        section.layers.push(air());
    }
    let index = index_of(pos);
    let state_of = |layer: &SectionLayer| {
        let entry = layer.indices.get(index).map_or(0, |&i| usize::from(i));
        layer.palette[entry].clone()
    };
    let held = section
        .layers
        .iter()
        .take(2)
        .position(|l| !state_of(l).is_air());
    let layer = &mut section.layers[held.unwrap_or(0)];
    let old = match held {
        Some(_) => state_of(layer),
        None => BlockState::new(view_data::AIR, vec![]),
    };
    let value = view_data::reach_value(sources);
    put(layer, index, with(&old, view_data::REACH, value));
}

impl ViewSource<'_> {
    fn mark(
        &self,
        entities: &dyn ChunkEntities,
        dim: Dimension,
        chunk: &mut Chunk,
    ) -> Result<(), WorldError> {
        let chests = cells_of(chunk, is_chest);
        let holders = cells_of(chunk, view_data::can_hold);
        let stands = match self.stands {
            Some(stack) => Some((stack, self.stands_near(entities, dim, chunk.pos))),
            None => None,
        };
        let stands = stands.filter(|(_, list)| !list.is_empty());
        if chests.is_empty() && holders.is_empty() && stands.is_none() {
            return Ok(());
        }
        let records = if chests.is_empty() && holders.is_empty() {
            Vec::new()
        } else {
            entities.block_entities_of(dim, chunk.pos)
        };
        let by_pos: HashMap<[i32; 3], &BlockEntity> = records.iter().map(|e| (e.pos, e)).collect();

        // By the cell reached into, in the order of the 3D scene: the block below comes first.
        let mut reached: BTreeMap<[i32; 3], Vec<Source>> = BTreeMap::new();
        for cell in &holders {
            let Some(entity) = by_pos.get(&cell.pos) else {
                continue;
            };
            let layer = &chunk.sections[cell.section].layers[cell.layer];
            let entry = layer.indices.get(cell.index).map_or(0, |&i| usize::from(i));
            let state = layer.palette[entry].clone();
            let map = |id| entities.map_image(id);
            let Some(data) = view_data::data_of(&entity.kind, &state, &map) else {
                continue;
            };
            if let Some(step) = view_data::reach_of(&state) {
                let [x, y, z] = cell.pos;
                let at = reached.entry([x, y + step, z]).or_default();
                at.push(Source::Block {
                    step,
                    state,
                    data: data.clone(),
                });
            }
            mark_cell(chunk, cell, view_data::DATA, data);
        }

        if !chests.is_empty() {
            self.mark_chests(entities, dim, chunk, &chests, &records)?;
        }
        if let Some((stack, list)) = stands {
            for stand in &list {
                let (cell, _) = details::stand_place(stand);
                let map = |id| entities.map_image(id);
                let data = view_data::stand_data(stand, &map);
                let parts = view_data::stand_parts(stack, &data);
                let offsets: BTreeSet<[i32; 3]> = parts.iter().map(|(o, _)| *o).collect();
                for offset in offsets {
                    let pos: [i32; 3] = std::array::from_fn(|a| cell[a] + offset[a]);
                    if (pos[0] >> 4, pos[2] >> 4) != (chunk.pos.x, chunk.pos.z) {
                        continue;
                    }
                    reached.entry(pos).or_default().push(Source::Stand {
                        offset,
                        data: data.clone(),
                    });
                }
            }
        }
        // Last, as it may add sections, which would move the cells above.
        for (pos, mut sources) in reached {
            // The block below before the one above, then the stands in their order.
            sources.sort_by_key(|s| match s {
                Source::Block { step, .. } => (0, -step),
                Source::Stand { .. } => (1, 0),
            });
            mark_reach(chunk, pos, &sources);
        }
        Ok(())
    }

    fn mark_chests(
        &self,
        entities: &dyn ChunkEntities,
        dim: Dimension,
        chunk: &mut Chunk,
        cells: &[Cell],
        records: &[BlockEntity],
    ) -> Result<(), WorldError> {
        let mut records = records.to_vec();
        let own = pairs(&records);
        // The half that records the pair may be the one in the next chunk.
        let next: BTreeSet<ChunkPos> = cells
            .iter()
            .filter(|c| !own.contains_key(&c.pos))
            .flat_map(|c| beside(c.pos))
            .collect();
        for pos in next {
            records.extend(entities.block_entities_of(dim, pos));
        }
        // The order of the 3D scene, which decides between records that disagree.
        records.sort_by_key(|e| (e.pos[0], e.pos[2], e.pos[1]));
        let partner = pairs(&records);

        let mut others: HashMap<ChunkPos, Option<Chunk>> = HashMap::new();
        let mut halves = Vec::new();
        for cell in cells {
            let Some(&other) = partner.get(&cell.pos) else {
                continue;
            };
            let at = ChunkPos {
                x: other[0] >> 4,
                z: other[2] >> 4,
            };
            let there = if at == chunk.pos {
                states_at(chunk, other)
            } else {
                if let std::collections::hash_map::Entry::Vacant(slot) = others.entry(at) {
                    slot.insert(self.world.read_chunk(dim, at)?);
                }
                others[&at]
                    .as_ref()
                    .map_or_else(Vec::new, |c| states_at(c, other))
            };
            let here = states_at(chunk, cell.pos);
            if let Some((_, left)) = left_half(cell.pos, other, &here, Some(&there)) {
                halves.push((cell, left));
            }
        }

        for (cell, left) in halves {
            let value = if left { LEFT } else { RIGHT };
            mark_cell(chunk, cell, HALF, value.to_string());
        }
        Ok(())
    }
}

impl WorldSource for ViewSource<'_> {
    fn dimensions(&self) -> Vec<Dimension> {
        self.world.dimensions()
    }

    fn chunks(&self, dim: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        self.world.chunks(dim)
    }

    fn read_chunk(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        let mut chunk = self.world.read_chunk(dim, pos)?;
        if let (Some(entities), Some(chunk)) = (self.entities, chunk.as_mut()) {
            self.mark(entities, dim, chunk)?;
        }
        Ok(chunk)
    }

    fn bounds(&self, dim: Dimension) -> Result<Option<Bounds>, WorldError> {
        self.world.bounds(dim)
    }

    fn stamp(&self) -> Option<Vec<u8>> {
        self.world.stamp()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world::{Biomes, Section, SectionLayer};

    use super::*;
    use crate::entities::BlockEntityKind;

    /// A world of chests at y 0, each with its name and the x, z its record names.
    #[derive(Default)]
    struct Chests(BTreeMap<[i32; 2], (&'static str, Option<[i32; 2]>)>);

    impl Chests {
        fn add(&mut self, at: [i32; 2], name: &'static str, pair: Option<[i32; 2]>) {
            self.0.insert(at, (name, pair));
        }

        /// What [`HALF`] says at (x, z).
        fn half(&self, [x, z]: [i32; 2]) -> Option<String> {
            let view = ViewSource::new(self, Some(self));
            let pos = ChunkPos {
                x: x >> 4,
                z: z >> 4,
            };
            let chunk = view.read_chunk(Dimension::Overworld, pos).unwrap().unwrap();
            let state = chunk.block(0, (x & 15) as usize, 0, (z & 15) as usize)?;
            state.properties.iter().find_map(|(n, v)| match v {
                PropValue::Str(v) if n == HALF => Some(v.clone()),
                _ => None,
            })
        }

        fn halves(&self, at: &[[i32; 2]]) -> Vec<Option<String>> {
            at.iter().map(|&a| self.half(a)).collect()
        }
    }

    impl WorldSource for Chests {
        fn dimensions(&self) -> Vec<Dimension> {
            vec![Dimension::Overworld]
        }

        fn chunks(&self, _: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
            Ok(Vec::new())
        }

        fn read_chunk(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
            let mut palette = vec![BlockState::new("minecraft:air", vec![])];
            let mut indices = vec![0u16; 4096];
            for (&[x, z], &(name, _)) in &self.0 {
                if (x >> 4, z >> 4) != (pos.x, pos.z) {
                    continue;
                }
                indices[(((z & 15) << 4) | (x & 15)) as usize] = palette.len() as u16;
                palette.push(BlockState::new(
                    format!("minecraft:{name}"),
                    vec![(
                        "minecraft:cardinal_direction".to_string(),
                        PropValue::Str("south".to_string()),
                    )],
                ));
            }
            Ok(Some(Chunk {
                pos,
                dimension: dim,
                sections: vec![Section {
                    y: 0,
                    layers: vec![SectionLayer { palette, indices }],
                }],
                biomes: Biomes {
                    palette: vec!["unknown".to_string()],
                    columns: vec![0; 256],
                },
            }))
        }

        fn bounds(&self, _: Dimension) -> Result<Option<Bounds>, WorldError> {
            Ok(None)
        }
    }

    impl ChunkEntities for Chests {
        fn block_entities_of(&self, _: Dimension, pos: ChunkPos) -> Vec<BlockEntity> {
            self.0
                .iter()
                .filter(|([x, z], _)| (x >> 4, z >> 4) == (pos.x, pos.z))
                .map(|(&[x, z], &(_, pair))| BlockEntity {
                    pos: [x, 0, z],
                    kind: BlockEntityKind::Chest { pair, lead: true },
                })
                .collect()
        }
    }

    fn both() -> Vec<Option<String>> {
        // Facing south, the viewer's left is the west half.
        vec![Some("left".to_string()), Some("right".to_string())]
    }

    #[test]
    fn a_pair_inside_a_chunk_across_chunks_and_across_regions_is_marked() {
        // x 15|16 is a chunk border, x 511|512 and -1|0 region borders.
        for west in [4, 15, 511, -1] {
            let (a, b) = ([west, 3], [west + 1, 3]);
            // Only one half names the other, the west one and then the east one.
            for (names, named) in [(a, b), (b, a)] {
                let mut chests = Chests::default();
                chests.add(names, "chest", Some(named));
                chests.add(named, "chest", None);
                assert_eq!(chests.halves(&[a, b]), both(), "{west} {names:?}");
            }
        }
    }

    #[test]
    fn a_pair_along_z_across_a_chunk_border_is_marked() {
        // Chests facing south stand side by side along x, so these two do not fit.
        let mut chests = Chests::default();
        chests.add([2, 15], "chest", Some([2, 16]));
        chests.add([2, 16], "chest", None);
        assert_eq!(chests.halves(&[[2, 15], [2, 16]]), [None, None]);
    }

    #[test]
    fn chests_that_are_no_pair_stay_single() {
        let mut chests = Chests::default();
        chests.add([4, 3], "chest", None);
        chests.add([5, 3], "chest", None);
        // Named, but of another kind.
        chests.add([8, 3], "chest", Some([9, 3]));
        chests.add([9, 3], "trapped_chest", None);
        // Named, but not there.
        chests.add([15, 3], "chest", Some([16, 3]));
        let at = [[4, 3], [5, 3], [8, 3], [9, 3], [15, 3]];
        assert_eq!(chests.halves(&at), vec![None; 5]);
    }

    #[test]
    fn a_row_of_four_is_two_pairs() {
        let mut chests = Chests::default();
        for x in 14..18 {
            let pair = match x {
                14 => Some([15, 0]),
                17 => Some([16, 0]),
                _ => None,
            };
            chests.add([x, 0], "chest", pair);
        }
        let at = [[14, 0], [15, 0], [16, 0], [17, 0]];
        assert_eq!(chests.halves(&at), [both(), both()].concat());
    }

    #[test]
    fn trapped_and_copper_chests_pair() {
        let mut chests = Chests::default();
        chests.add([0, 0], "trapped_chest", Some([1, 0]));
        chests.add([1, 0], "trapped_chest", None);
        chests.add([4, 0], "copper_chest", Some([5, 0]));
        chests.add([5, 0], "waxed_oxidized_copper_chest", None);
        assert_eq!(chests.halves(&[[0, 0], [1, 0]]), both());
        assert_eq!(chests.halves(&[[4, 0], [5, 0]]), both());
    }
}
