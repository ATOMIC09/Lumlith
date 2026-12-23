//! The pictures of a world's maps, and the image names under which models show them.
//!
//! A name holds the id and a hash of the map's own colours, so maps with the same id in two open
//! worlds never mix. No picture is kept: [`PackStack::image`](crate::packs::PackStack::image)
//! reads it again from the open world that has it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use crate::BedrockWorld;
use crate::db::{Db, Entry};
use crate::nbt::{Tag, read_root};
use crate::packs::{PackStack, RgbaImage};

/// How the image names of maps start.
pub(crate) const PREFIX: &str = "world/map/";

/// The paper under the parts of a map never explored.
const PAPER: &str = "textures/map/map_background";

/// The side of a map's picture in texels.
const SIDE: u32 = 128;

/// The map records of the open worlds; a closed world drops out.
static OPEN: Mutex<Vec<Weak<Records>>> = Mutex::new(Vec::new());

/// The map records of one world, which holds the only lasting reference to them.
pub(crate) struct Records {
    db: Arc<Db>,
    entries: HashMap<i64, Entry>,
}

impl Records {
    /// The records at `entries` of `db`, listed among the open worlds.
    pub(crate) fn open(db: Arc<Db>, entries: HashMap<i64, Entry>) -> Arc<Records> {
        let records = Arc::new(Records { db, entries });
        let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
        open.retain(|r| r.strong_count() > 0);
        open.push(Arc::downgrade(&records));
        records
    }

    /// The bytes of the record of map `id`, if there is one that can be read.
    pub(crate) fn record(&self, id: i64) -> Option<Vec<u8>> {
        let key = format!("map_{id}");
        self.db.value(key.as_bytes(), self.entries.get(&id)?).ok()
    }

    /// The colours of map `id`.
    fn picture(&self, id: i64) -> Option<RgbaImage> {
        decode(&self.record(id)?)
    }
}

/// The picture of a map record; `None` when the record is broken or of another size.
fn decode(record: &[u8]) -> Option<RgbaImage> {
    let (_, root, _) = read_root(record).ok()?;
    let side = |key| match *root.get(key)? {
        Tag::Short(v) => u32::try_from(v).ok(),
        Tag::Int(v) => u32::try_from(v).ok(),
        _ => None,
    };
    if side("width")? != SIDE || side("height")? != SIDE {
        return None;
    }
    let Tag::ByteArray(colours) = root.get("colors")? else {
        return None;
    };
    (colours.len() == (SIDE * SIDE * 4) as usize).then(|| RgbaImage {
        width: SIDE,
        height: SIDE,
        pixels: colours.clone(),
    })
}

/// Lays `map` over `paper`, which is stretched to the map's size.
fn over_paper(mut map: RgbaImage, paper: &RgbaImage) -> RgbaImage {
    let (w, h) = (map.width, map.height);
    for (i, texel) in map.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let at = (y * paper.height / h) * paper.width + x * paper.width / w;
        let under = &paper.pixels[at as usize * 4..][..4];
        let a = u32::from(texel[3]);
        for c in 0..3 {
            let mixed = u32::from(texel[c]) * a + u32::from(under[c]) * (255 - a);
            texel[c] = ((mixed + 127) / 255) as u8;
        }
        texel[3] = texel[3].max(under[3]);
    }
    map
}

/// The image name of map `id` with these colours. The hash is FNV-1a, the same in every build.
fn name_of(id: i64, picture: &RgbaImage) -> String {
    let hash = picture
        .pixels
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    format!("{PREFIX}{id}/{hash:016x}")
}

/// The picture of a name given by [`map_image_name`], laid on the paper of `stack`; `None` when
/// no open world has it any more.
pub(crate) fn named_picture(name: &str, stack: &PackStack) -> Option<RgbaImage> {
    let id = name.strip_prefix(PREFIX)?.split('/').next()?.parse().ok()?;
    // Collected first: the records are read without holding the lock.
    let open: Vec<Arc<Records>> = {
        let open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
        open.iter().filter_map(Weak::upgrade).collect()
    };
    let picture = open
        .iter()
        .filter_map(|records| records.picture(id))
        .find(|picture| name_of(id, picture) == name)?;
    Some(match stack.image(PAPER) {
        Ok(paper) if paper.width > 0 && paper.height > 0 => over_paper(picture, &paper),
        _ => picture,
    })
}

/// The image name of map `id` of `world` for a model face; `None` when the world has no readable
/// record of it.
pub fn map_image_name(world: &BedrockWorld, id: i64) -> Option<String> {
    Some(name_of(id, &decode(&world.map_record(id)?)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil::{build_batch, write_log};

    /// A little-endian map record with `colours` colour bytes.
    fn record(side: i32, colours: usize) -> Vec<u8> {
        let tag = |out: &mut Vec<u8>, kind: u8, name: &str| {
            out.push(kind);
            out.extend((name.len() as u16).to_le_bytes());
            out.extend(name.as_bytes());
        };
        let mut out = Vec::new();
        tag(&mut out, 10, "");
        for name in ["width", "height"] {
            tag(&mut out, 3, name);
            out.extend(side.to_le_bytes());
        }
        tag(&mut out, 7, "colors");
        out.extend((colours as i32).to_le_bytes());
        out.extend((0..colours).map(|i| (i % 251) as u8));
        out.push(0);
        out
    }

    #[test]
    fn records_are_read_and_broken_ones_refused() {
        let good = record(128, 65_536);
        let picture = decode(&good).unwrap();
        assert_eq!((picture.width, picture.height), (128, 128));
        assert_eq!(picture.pixels[252], 1);
        assert_eq!(decode(&good[..good.len() / 2]), None);
        assert_eq!(decode(&record(64, 65_536)), None);
        assert_eq!(decode(&record(128, 100)), None);
        assert_eq!(decode(&[]), None);
    }

    #[test]
    fn unexplored_texels_show_the_paper() {
        let one = |pixels: [u8; 4]| RgbaImage {
            width: 1,
            height: 1,
            pixels: pixels.to_vec(),
        };
        let paper = one([200, 180, 150, 255]);
        assert_eq!(over_paper(one([0; 4]), &paper), paper);
        let seen = one([10, 20, 30, 255]);
        assert_eq!(over_paper(seen.clone(), &paper), seen);
    }

    /// A world folder under the temporary folder whose map 7 is filled with `colour`.
    fn world(name: &str, colour: u8) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("chunkray-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("db")).unwrap();
        // An empty level.dat compound behind its version and length.
        std::fs::write(
            dir.join("level.dat"),
            [10, 0, 0, 0, 4, 0, 0, 0, 10, 0, 0, 0],
        )
        .unwrap();
        // A manifest that names log 8 as the first live one, and no tables.
        let db = dir.join("db");
        std::fs::write(db.join("MANIFEST-000001"), write_log(&[vec![2, 8]])).unwrap();
        std::fs::write(db.join("CURRENT"), "MANIFEST-000001\n").unwrap();
        let mut map = record(128, 65_536);
        let end = map.len() - 1;
        map[end - 65_536..end].fill(colour);
        let batch = build_batch(1, &[(1, b"map_7", &map)]);
        std::fs::write(db.join("000008.log"), write_log(&[batch])).unwrap();
        dir
    }

    #[test]
    fn two_worlds_with_the_same_id_keep_their_own_picture() {
        let Some(packs) = std::env::var_os("CHUNKRAY_PACKS") else {
            eprintln!("CHUNKRAY_PACKS is not set; skipping");
            return;
        };
        let stack = PackStack::open(packs.as_ref()).unwrap();
        // Opaque, so the paper does not show through.
        let dirs = [world("maps-first", 255), world("maps-second", 254)];
        let [first, second] = dirs.each_ref().map(|d| BedrockWorld::open(d).unwrap());
        let names = [&first, &second].map(|w| map_image_name(w, 7).unwrap());
        assert_ne!(names[0], names[1]);
        assert_eq!(map_image_name(&first, 8), None);
        let colour = |name: &str| stack.image(name).map(|i| i.pixels[0]).ok();
        assert_eq!(colour(&names[0]), Some(255));
        assert_eq!(colour(&names[1]), Some(254));
        drop(first);
        assert_eq!(colour(&names[0]), None);
        assert_eq!(colour(&names[1]), Some(254));
        drop(second);
        dirs.iter()
            .for_each(|d| std::fs::remove_dir_all(d).unwrap());
    }
}
