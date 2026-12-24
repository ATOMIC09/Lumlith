//! The region files of the isometric view, in the container of the map's cache.

use std::path::PathBuf;

use blocks::Context;
use map::{Reader, open, put_state, put_varint, seal, write_atomic};
use scene::BRICK_CELLS;
use world::{Dimension, RegionPos};

use crate::region::{BIOME_SIDE, GRID_SIDE, HIDDEN, UNIFORM, heights};
use crate::{ALL_SIDES, Counts, Entry, Region};

/// The first bytes of every file.
const MAGIC: &[u8; 6] = b"LLISO\0";
/// The layout of the files; change it whenever the layout or what is stored changes.
pub const FORMAT_VERSION: u32 = 13;
/// The compression level of the files (0 to 9).
const LEVEL: u32 = 6;

/// The kinds of brick in a file.
const EMPTY: u8 = 0;
const COVERED: u8 = 1;
const ONE: u8 = 2;
const CELLS: u8 = 3;

/// The bytes of a palette entry; the palette is sorted by them.
pub(crate) fn entry_bytes(e: &Entry) -> Vec<u8> {
    let mut out = Vec::new();
    put_state(&mut out, &e.layer0);
    match &e.layer1 {
        Some(l1) => {
            out.push(1);
            put_state(&mut out, l1);
        }
        None => out.push(0),
    }
    put_varint(&mut out, u64::from(e.ctx.layer0));
    put_varint(&mut out, u64::from(e.ctx.layer1));
    out
}

/// The height cut and the margin, for the header.
fn tag(cut: Option<i32>, margin: i32) -> [u8; 9] {
    let mut out = [0; 9];
    out[0] = u8::from(cut.is_some());
    out[1..5].copy_from_slice(&cut.unwrap_or(0).to_le_bytes());
    out[5..].copy_from_slice(&margin.to_le_bytes());
    out
}

fn dim_byte(dim: Dimension) -> u8 {
    match dim {
        Dimension::Overworld => 0,
        Dimension::Nether => 1,
        Dimension::End => 2,
    }
}

/// The payload: the region's place, counts and palette, one byte per brick, the cells of the
/// uniform bricks, those of the stored bricks and the biomes.
fn payload(r: &Region) -> Vec<u8> {
    let mut out = vec![dim_byte(r.dim)];
    out.extend_from_slice(&r.pos.x.to_le_bytes());
    out.extend_from_slice(&r.pos.z.to_le_bytes());
    let c = r.counts;
    for v in [c.chunks, c.stored, c.kept, c.uniform, c.hidden] {
        put_varint(&mut out, v);
    }
    put_varint(&mut out, r.palette.len() as u64);
    for e in &r.palette {
        out.extend_from_slice(&entry_bytes(e));
    }
    out.extend(r.bricks.iter().map(|&b| match b {
        0 => EMPTY,
        HIDDEN => COVERED,
        b if b & UNIFORM != 0 => ONE,
        _ => CELLS,
    }));
    let uniform = r.bricks.iter().filter(|&&b| b & UNIFORM != 0);
    for v in uniform.map(|&b| b as u16).chain(r.pool.iter().copied()) {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for b in &r.biomes {
        out.extend_from_slice(&b.to_le_bytes());
    }
    out
}

/// The bytes of the file of `r` for a world with `stamp`.
pub fn encode(r: &Region, stamp: &[u8]) -> Vec<u8> {
    let tag = tag(r.cut, r.margin);
    seal(MAGIC, FORMAT_VERSION, &tag, stamp, &payload(r), LEVEL)
}

/// `n` values of two bytes each.
fn words(r: &mut Reader<'_>, n: usize) -> Result<Vec<u16>, String> {
    Ok(r.take(n * 2)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect())
}

/// The region in the file bytes `bytes`; an error says why the file was refused.
pub fn decode(bytes: &[u8], stamp: &[u8], cut: Option<i32>, margin: i32) -> Result<Region, String> {
    let data = open(bytes, MAGIC, FORMAT_VERSION, &tag(cut, margin), stamp)?;
    let mut r = Reader::new(&data);
    let dim = match r.u8()? {
        0 => Dimension::Overworld,
        1 => Dimension::Nether,
        2 => Dimension::End,
        _ => return Err("unknown dimension".to_string()),
    };
    let pos = RegionPos {
        x: r.i32()?,
        z: r.i32()?,
    };
    // Far enough inside the coordinate limit that the region's box can be computed.
    if pos.x.unsigned_abs() > 1 << 19 || pos.z.unsigned_abs() > 1 << 19 {
        return Err("region out of range".to_string());
    }
    let (min_y, max_y) = heights(dim, cut)?;
    let counts = Counts {
        chunks: r.varint()?,
        stored: r.varint()?,
        kept: r.varint()?,
        uniform: r.varint()?,
        hidden: r.varint()?,
    };
    let len = r.varint()?;
    if len >= u64::from(u16::MAX) {
        return Err("too many palette entries".to_string());
    }
    let mut palette = Vec::new();
    for _ in 0..len {
        let layer0 = r.state()?;
        let layer1 = match r.u8()? {
            0 => None,
            1 => Some(r.state()?),
            _ => return Err("bad layer 1 flag".to_string()),
        };
        let mut context = || u32::try_from(r.varint()?).map_err(|_| "context too big".to_string());
        let ctx = Context {
            layer0: context()?,
            layer1: context()?,
        };
        palette.push(Entry {
            layer0,
            layer1,
            ctx,
        });
    }
    let grid_y = ((max_y - min_y) as usize).div_ceil(scene::BRICK);
    let kinds = r.take(GRID_SIDE * GRID_SIDE * grid_y)?.to_vec();
    if kinds.iter().any(|&k| k > CELLS) {
        return Err("unknown kind of brick".to_string());
    }
    let count = |kind| kinds.iter().filter(|&&k| k == kind).count();
    let uniform = words(&mut r, count(ONE))?;
    let pool = words(&mut r, count(CELLS) * BRICK_CELLS)?;
    let biomes = words(&mut r, BIOME_SIDE * BIOME_SIDE)?;
    if !r.is_done() {
        return Err("bytes left over".to_string());
    }
    if uniform.iter().chain(&pool).any(|&c| u64::from(c) > len) {
        return Err("a cell is not in the palette".to_string());
    }
    let mut uniform = uniform.into_iter();
    let mut stored = 0;
    let bricks = kinds
        .iter()
        .map(|&k| match k {
            EMPTY => 0,
            COVERED => HIDDEN,
            ONE => UNIFORM | u32::from(uniform.next().expect("counted above")),
            _ => {
                stored += 1;
                stored
            }
        })
        .collect();
    Ok(Region {
        dim,
        pos,
        cut,
        margin,
        sides: ALL_SIDES,
        counts,
        palette,
        bricks,
        pool,
        biomes,
    })
}

/// The cache folder of a world, and what its files must carry.
#[derive(Debug, Clone)]
pub struct IsoCache {
    dir: PathBuf,
    stamp: Vec<u8>,
    cut: Option<i32>,
    margin: i32,
}

impl IsoCache {
    /// A cache in `dir` for a world with `stamp`, of regions scanned with `cut` and `margin`.
    pub fn new(dir: impl Into<PathBuf>, stamp: Vec<u8>, cut: Option<i32>, margin: i32) -> IsoCache {
        IsoCache {
            dir: dir.into(),
            stamp,
            cut,
            margin,
        }
    }

    /// The file of a region: `<dir>/<dim>/r.<rx>.<rz>.iso`, or `<dir>/<dim>-top<y>/...` for a cut.
    pub fn path(&self, dim: Dimension, region: RegionPos) -> PathBuf {
        let name = ["overworld", "nether", "end"][usize::from(dim_byte(dim))];
        let folder = match self.cut {
            Some(y) => format!("{name}-top{y}"),
            None => name.to_string(),
        };
        self.dir
            .join(folder)
            .join(format!("r.{}.{}.iso", region.x, region.z))
    }

    /// The region from its file and the file's size, or `None` when there is no usable file.
    pub fn load(&self, dim: Dimension, region: RegionPos) -> Option<(Region, u64)> {
        let bytes = std::fs::read(self.path(dim, region)).ok()?;
        let found = decode(&bytes, &self.stamp, self.cut, self.margin).ok()?;
        (found.dim == dim && found.pos == region).then_some((found, bytes.len() as u64))
    }

    /// Writes the file of `region`, which must have the cache's cut and margin; returns its size.
    pub fn store(&self, region: &Region) -> std::io::Result<u64> {
        if region.cut != self.cut || region.margin != self.margin {
            return Err(std::io::Error::other(
                "the region was scanned in another way",
            ));
        }
        if !region.is_complete() {
            return Err(std::io::Error::other(
                "the region does not hold all four directions",
            ));
        }
        let bytes = encode(region, &self.stamp);
        write_atomic(&self.path(region.dim, region.pos), &bytes)?;
        Ok(bytes.len() as u64)
    }
}
