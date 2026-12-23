//! For the views that read block states only: the chests of a large chest get a property of our
//! own, `chunkray:half`, that says which half they are. What pairs two chests is in their block
//! entities, not in their states.

use std::collections::{BTreeSet, HashMap};

use world::{BlockState, Bounds, Chunk, ChunkPos, Dimension, PropValue, WorldError, WorldSource};

use crate::BedrockWorld;
use crate::details::chest::{left_half, pairs};
use crate::entities::BlockEntity;
use crate::models::is_double_chest;

/// The name of the property. It is never in a world's own states.
pub const HALF: &str = "chunkray:half";
/// The value of [`HALF`] for the half a viewer in front sees on the left.
pub const LEFT: &str = "left";
const RIGHT: &str = "right";

/// Where the block entities of a chunk come from.
pub trait ChunkEntities: Sync + Send {
    /// The block entities whose block is in the chunk at `pos`.
    fn block_entities_of(&self, dim: Dimension, pos: ChunkPos) -> Vec<BlockEntity>;
}

impl ChunkEntities for BedrockWorld {
    fn block_entities_of(&self, dim: Dimension, pos: ChunkPos) -> Vec<BlockEntity> {
        self.chunk_block_entities(dim, pos)
    }
}

/// A world whose chests of a pair carry [`HALF`]; everything else is as in the world.
pub struct ViewSource<'a> {
    world: &'a dyn WorldSource,
    entities: Option<&'a dyn ChunkEntities>,
}

impl<'a> ViewSource<'a> {
    /// `world` with its chest halves told by `entities`; unchanged without them.
    pub fn new(world: &'a dyn WorldSource, entities: Option<&'a dyn ChunkEntities>) -> Self {
        ViewSource { world, entities }
    }
}

/// A chest of the chunk that could be half of a large one.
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

fn chest_cells(chunk: &Chunk) -> Vec<Cell> {
    let mut out = Vec::new();
    for (s, section) in chunk.sections.iter().enumerate() {
        for (l, layer) in section.layers.iter().enumerate() {
            // Most sections hold no chest, which the palette tells at once.
            if !layer.palette.iter().any(is_chest) {
                continue;
            }
            let wanted: Vec<bool> = layer.palette.iter().map(is_chest).collect();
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

impl ViewSource<'_> {
    fn mark(
        &self,
        entities: &dyn ChunkEntities,
        dim: Dimension,
        chunk: &mut Chunk,
    ) -> Result<(), WorldError> {
        let cells = chest_cells(chunk);
        if cells.is_empty() {
            return Ok(());
        }
        let mut records = entities.block_entities_of(dim, chunk.pos);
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
        for cell in &cells {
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

        // The palette entry made for an entry and a half.
        let mut made: HashMap<(usize, usize, u16, bool), u16> = HashMap::new();
        for (cell, left) in halves {
            let layer = &mut chunk.sections[cell.section].layers[cell.layer];
            if layer.indices.is_empty() {
                layer.indices = vec![0; 4096];
            }
            let old = layer.indices[cell.index];
            let new = *made
                .entry((cell.section, cell.layer, old, left))
                .or_insert_with(|| {
                    let state = &layer.palette[usize::from(old)];
                    let mut properties = state.properties.clone();
                    let value = if left { LEFT } else { RIGHT };
                    properties.push((HALF.to_string(), PropValue::Str(value.to_string())));
                    let state = BlockState::new(state.name.clone(), properties);
                    layer.palette.push(state);
                    (layer.palette.len() - 1) as u16
                });
            layer.indices[cell.index] = new;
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
