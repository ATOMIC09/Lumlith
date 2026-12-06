/// A dimension of a world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dimension {
    Overworld,
    Nether,
    End,
}

/// Chunk coordinates (16 x 16 blocks each).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

/// Region coordinates (32 x 32 chunks each).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RegionPos {
    pub x: i32,
    pub z: i32,
}

impl ChunkPos {
    /// The region holding this chunk (floor division, so chunk -1 is in region -1).
    pub fn region(self) -> RegionPos {
        RegionPos {
            x: self.x.div_euclid(32),
            z: self.z.div_euclid(32),
        }
    }
}

impl RegionPos {
    /// True when the chunk lies inside this region.
    pub fn contains(self, chunk: ChunkPos) -> bool {
        chunk.region() == self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region_of(x: i32, z: i32) -> (i32, i32) {
        let r = ChunkPos { x, z }.region();
        (r.x, r.z)
    }

    #[test]
    fn region_uses_floor_division() {
        assert_eq!(region_of(-1, -1), (-1, -1));
        assert_eq!(region_of(31, 32), (0, 1));
        assert_eq!(region_of(-32, -33), (-1, -2));
        assert_eq!(region_of(0, 0), (0, 0));
    }

    #[test]
    fn region_contains() {
        let r = RegionPos { x: -1, z: 0 };
        assert!(r.contains(ChunkPos { x: -1, z: 0 }));
        assert!(r.contains(ChunkPos { x: -32, z: 31 }));
        assert!(!r.contains(ChunkPos { x: 0, z: 0 }));
        assert!(!r.contains(ChunkPos { x: -33, z: 0 }));
    }
}
