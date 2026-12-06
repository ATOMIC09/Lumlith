use crate::{
    Biomes, BlockState, Bounds, Chunk, ChunkPos, Dimension, PropValue, Section, SectionLayer,
    WorldError, WorldSource,
};

/// The blocks the synthetic world is made of.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Air,
    Bedrock,
    Stone,
    Dirt,
    Grass,
    Water,
    Fence,
    Netherrack,
    EndStone,
}

impl Kind {
    fn state(self) -> BlockState {
        let name = match self {
            Kind::Air => "minecraft:air",
            Kind::Bedrock => "minecraft:bedrock",
            Kind::Stone => "minecraft:stone",
            Kind::Dirt => "minecraft:dirt",
            Kind::Grass => "minecraft:grass_block",
            Kind::Water => "minecraft:water",
            Kind::Fence => "minecraft:oak_fence",
            Kind::Netherrack => "minecraft:netherrack",
            Kind::EndStone => "minecraft:end_stone",
        };
        let props = if self == Kind::Water {
            vec![("liquid_depth".to_string(), PropValue::Int(0))]
        } else {
            vec![]
        };
        BlockState::new(name, props)
    }
}

/// A deterministic world generated on demand, with no stored data.
#[derive(Clone, Debug)]
pub struct SyntheticWorld {
    _private: (),
}

impl SyntheticWorld {
    /// Builds the world named by `spec`; only `"synthetic:demo"` is known.
    pub fn from_spec(spec: &str) -> Option<SyntheticWorld> {
        (spec == "synthetic:demo").then_some(SyntheticWorld { _private: () })
    }
}

/// Chunk range (inclusive, both axes) and block y range (max exclusive) of a dimension.
fn extent(dim: Dimension) -> (i32, i32, i32, i32) {
    match dim {
        Dimension::Overworld => (-2, 1, -64, 320),
        Dimension::Nether => (0, 1, 0, 128),
        Dimension::End => (0, 0, 0, 256),
    }
}

/// Height of the overworld surface at a world column.
fn surface(wx: i32, wz: i32) -> i32 {
    62 + (wx + wz).rem_euclid(8)
}

/// The block in `layer` at world column (wx, wz), world height y.
/// (lx, lz) is the column inside its chunk.
fn block_kind(dim: Dimension, layer: usize, wx: i32, y: i32, wz: i32, lx: i32, lz: i32) -> Kind {
    match dim {
        Dimension::Overworld => {
            let h = surface(wx, wz);
            if lx == 0 && lz == 0 && y == 63 {
                return if layer == 0 { Kind::Fence } else { Kind::Water };
            }
            if layer != 0 {
                return Kind::Air;
            }
            if y == -64 {
                Kind::Bedrock
            } else if y <= h - 4 {
                Kind::Stone
            } else if y < h {
                Kind::Dirt
            } else if y == h {
                Kind::Grass
            } else if y <= 64 {
                // Only reached when the surface is below sea level.
                Kind::Water
            } else {
                Kind::Air
            }
        }
        Dimension::Nether => match y {
            _ if layer != 0 => Kind::Air,
            0 | 127 => Kind::Bedrock,
            1..=40 => Kind::Netherrack,
            _ => Kind::Air,
        },
        Dimension::End => match y {
            40..=49 if layer == 0 => Kind::EndStone,
            _ => Kind::Air,
        },
    }
}

fn biome_palette(dim: Dimension) -> Vec<String> {
    let names: &[&str] = match dim {
        Dimension::Overworld => &["minecraft:ocean", "minecraft:plains"],
        Dimension::Nether => &["minecraft:nether_wastes"],
        Dimension::End => &["minecraft:the_end"],
    };
    names.iter().map(|s| s.to_string()).collect()
}

/// Builds one layer from 4096 kinds; `None` when the layer is all air.
fn build_layer(kinds: &[Kind]) -> Option<SectionLayer> {
    if kinds.iter().all(|k| *k == Kind::Air) {
        return None;
    }
    let mut palette: Vec<Kind> = Vec::new();
    let mut indices = Vec::with_capacity(kinds.len());
    for k in kinds {
        let i = match palette.iter().position(|p| p == k) {
            Some(i) => i,
            None => {
                palette.push(*k);
                palette.len() - 1
            }
        };
        indices.push(i as u16);
    }
    if palette.len() == 1 {
        indices.clear();
    }
    Some(SectionLayer {
        palette: palette.into_iter().map(Kind::state).collect(),
        indices,
    })
}

fn generate(dim: Dimension, pos: ChunkPos) -> Chunk {
    let (_, _, min_y, max_y) = extent(dim);
    let mut sections = Vec::new();
    for sy in (min_y / 16)..(max_y / 16) {
        let mut layer_kinds = [Vec::with_capacity(4096), Vec::with_capacity(4096)];
        for i in 0..4096 {
            let (lx, ly, lz) = (i & 15, i >> 8, (i >> 4) & 15);
            let (wx, wz) = (pos.x * 16 + lx, pos.z * 16 + lz);
            let y = sy * 16 + ly;
            for (layer, kinds) in layer_kinds.iter_mut().enumerate() {
                kinds.push(block_kind(dim, layer, wx, y, wz, lx, lz));
            }
        }
        let Some(layer0) = build_layer(&layer_kinds[0]) else {
            // Layer 0 is empty; nothing in the synthetic world puts blocks only in layer 1.
            continue;
        };
        let mut layers = vec![layer0];
        layers.extend(build_layer(&layer_kinds[1]));
        sections.push(Section {
            y: sy as i8,
            layers,
        });
    }

    let palette = biome_palette(dim);
    let columns = (0..256)
        .map(|i| {
            let (lx, lz) = (i & 15, i >> 4);
            let ocean =
                dim == Dimension::Overworld && surface(pos.x * 16 + lx, pos.z * 16 + lz) < 64;
            if dim == Dimension::Overworld && !ocean {
                1
            } else {
                0
            }
        })
        .collect();
    Chunk {
        pos,
        dimension: dim,
        sections,
        biomes: Biomes { palette, columns },
    }
}

impl WorldSource for SyntheticWorld {
    fn dimensions(&self) -> Vec<Dimension> {
        vec![Dimension::Overworld, Dimension::Nether, Dimension::End]
    }

    fn chunks(&self, dim: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        let (lo, hi, _, _) = extent(dim);
        let mut out = Vec::new();
        for x in lo..=hi {
            for z in lo..=hi {
                out.push(ChunkPos { x, z });
            }
        }
        Ok(out)
    }

    fn read_chunk(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        let (lo, hi, _, _) = extent(dim);
        let inside = (lo..=hi).contains(&pos.x) && (lo..=hi).contains(&pos.z);
        Ok(inside.then(|| generate(dim, pos)))
    }

    fn bounds(&self, dim: Dimension) -> Result<Option<Bounds>, WorldError> {
        let (lo, hi, min_y, max_y) = extent(dim);
        Ok(Some(Bounds {
            min: ChunkPos { x: lo, z: lo },
            max: ChunkPos { x: hi, z: hi },
            min_y,
            max_y,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn demo() -> Box<dyn WorldSource> {
        Box::new(SyntheticWorld::from_spec("synthetic:demo").unwrap())
    }

    /// Counts non-air blocks of one layer over every chunk of a dimension.
    fn count(world: &dyn WorldSource, dim: Dimension, layer: usize) -> usize {
        let mut n = 0;
        for pos in world.chunks(dim).unwrap() {
            let chunk = world.read_chunk(dim, pos).unwrap().unwrap();
            for y in -64..320 {
                for z in 0..16 {
                    for x in 0..16 {
                        if chunk.block(layer, x, y, z).is_some() {
                            n += 1;
                        }
                    }
                }
            }
        }
        n
    }

    #[test]
    fn spec_parsing() {
        assert!(SyntheticWorld::from_spec("synthetic:demo").is_some());
        assert!(SyntheticWorld::from_spec("synthetic:other").is_none());
        assert!(SyntheticWorld::from_spec("demo").is_none());
    }

    #[test]
    fn dimensions_chunks_and_bounds() {
        let w = demo();
        assert_eq!(
            w.dimensions(),
            vec![Dimension::Overworld, Dimension::Nether, Dimension::End]
        );
        let chunks = w.chunks(Dimension::Overworld).unwrap();
        assert_eq!(chunks.len(), 16);
        assert!(chunks.windows(2).all(|p| p[0] < p[1]));
        assert_eq!(w.chunks(Dimension::Nether).unwrap().len(), 4);
        assert_eq!(w.chunks(Dimension::End).unwrap().len(), 1);

        let b = w.bounds(Dimension::Overworld).unwrap().unwrap();
        assert_eq!(
            (b.min, b.max),
            (ChunkPos { x: -2, z: -2 }, ChunkPos { x: 1, z: 1 })
        );
        assert_eq!((b.min_y, b.max_y), (-64, 320));
        let b = w.bounds(Dimension::Nether).unwrap().unwrap();
        assert_eq!(
            (b.min, b.max),
            (ChunkPos { x: 0, z: 0 }, ChunkPos { x: 1, z: 1 })
        );
        assert_eq!((b.min_y, b.max_y), (0, 128));
        let b = w.bounds(Dimension::End).unwrap().unwrap();
        assert_eq!(
            (b.min, b.max),
            (ChunkPos { x: 0, z: 0 }, ChunkPos { x: 0, z: 0 })
        );
        assert_eq!((b.min_y, b.max_y), (0, 256));
    }

    #[test]
    fn block_counts() {
        let w = demo();
        assert_eq!(count(&*w, Dimension::Overworld, 0), 536_064);
        assert_eq!(count(&*w, Dimension::Nether, 0), 43_008);
        assert_eq!(count(&*w, Dimension::End, 0), 2_560);
        assert_eq!(count(&*w, Dimension::Overworld, 1), 16);
    }

    #[test]
    fn overworld_has_six_distinct_states() {
        let w = demo();
        let mut seen = HashSet::new();
        for pos in w.chunks(Dimension::Overworld).unwrap() {
            let chunk = w.read_chunk(Dimension::Overworld, pos).unwrap().unwrap();
            for section in &chunk.sections {
                for layer in &section.layers {
                    for (i, idx) in layer.indices.iter().enumerate() {
                        let s = &layer.palette[*idx as usize];
                        if !s.is_air() && i < 4096 {
                            seen.insert(s.clone());
                        }
                    }
                    if layer.indices.is_empty() && !layer.palette[0].is_air() {
                        seen.insert(layer.palette[0].clone());
                    }
                }
            }
        }
        let names: HashSet<_> = seen.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(seen.len(), 6);
        for n in [
            "minecraft:bedrock",
            "minecraft:stone",
            "minecraft:dirt",
            "minecraft:grass_block",
            "minecraft:water",
            "minecraft:oak_fence",
        ] {
            assert!(names.contains(n), "missing {n}");
        }
    }

    #[test]
    fn reads_are_repeatable_and_missing_chunks_are_none() {
        let w = demo();
        let pos = ChunkPos { x: -1, z: 1 };
        let a = w.read_chunk(Dimension::Overworld, pos).unwrap();
        let b = w.read_chunk(Dimension::Overworld, pos).unwrap();
        assert!(a.is_some());
        assert_eq!(a, b);
        assert!(
            w.read_chunk(Dimension::Overworld, ChunkPos { x: 2, z: 0 })
                .unwrap()
                .is_none()
        );
        assert!(
            w.read_chunk(Dimension::End, ChunkPos { x: 1, z: 0 })
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn fence_water_and_biome() {
        let w = demo();
        let chunk = w
            .read_chunk(Dimension::Overworld, ChunkPos { x: 0, z: 0 })
            .unwrap()
            .unwrap();
        assert_eq!(
            chunk.block(0, 0, 63, 0).unwrap().name,
            "minecraft:oak_fence"
        );
        assert_eq!(chunk.block(1, 0, 63, 0).unwrap().name, "minecraft:water");
        assert_eq!(chunk.biomes.get(0, 0), "minecraft:ocean");
        assert_eq!(chunk.biomes.columns.len(), 256);
        // Column (2, 0) has surface 64, so it is plains.
        assert_eq!(chunk.biomes.get(2, 0), "minecraft:plains");
    }
}
