//! The pictures of a world's maps, and the image names under which models show them.
//!
//! A name holds a hash of the picture, so maps with the same id in two open worlds never mix.
//! [`PackStack::image`](crate::packs::PackStack::image) resolves the names like pack images.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, PoisonError};

use crate::BedrockWorld;
use crate::nbt::{Tag, read_root};
use crate::packs::{PackStack, RgbaImage};

/// How the image names of maps start.
pub(crate) const PREFIX: &str = "world/map/";

/// The paper under the parts of a map never explored.
const PAPER: &str = "textures/map/map_background";

/// The side of a map's picture in texels.
const SIDE: u32 = 128;

/// The pictures that have a name, kept while the program runs.
static NAMED: Mutex<Option<HashMap<String, RgbaImage>>> = Mutex::new(None);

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

/// Keeps `picture` and gives the name it is found under.
fn name_picture(id: i64, picture: RgbaImage) -> String {
    let mut hasher = DefaultHasher::new();
    (picture.width, picture.height, &picture.pixels).hash(&mut hasher);
    let name = format!("{PREFIX}{id}/{:016x}", hasher.finish());
    let mut named = NAMED.lock().unwrap_or_else(PoisonError::into_inner);
    named
        .get_or_insert_default()
        .entry(name.clone())
        .or_insert(picture);
    name
}

/// The picture of a name given by [`map_image_name`].
pub(crate) fn named_picture(name: &str) -> Option<RgbaImage> {
    let named = NAMED.lock().unwrap_or_else(PoisonError::into_inner);
    named.as_ref()?.get(name).cloned()
}

/// Reads map `id` of `world`, lays it on the paper of the packs and gives the image name for a
/// model face; `None` when the world has no readable record of it.
pub fn map_image_name(world: &BedrockWorld, stack: &PackStack, id: i64) -> Option<String> {
    let picture = decode(&world.map_record(id)?)?;
    let picture = match stack.image(PAPER) {
        Ok(paper) if paper.width > 0 && paper.height > 0 => over_paper(picture, &paper),
        _ => picture,
    };
    Some(name_picture(id, picture))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn two_worlds_with_the_same_id_keep_their_own_picture() {
        let one = |v: u8| RgbaImage {
            width: 1,
            height: 1,
            pixels: vec![v; 4],
        };
        let (first, second) = (name_picture(-7, one(1)), name_picture(-7, one(2)));
        assert_ne!(first, second);
        assert_eq!(named_picture(&first), Some(one(1)));
        assert_eq!(named_picture(&second), Some(one(2)));
        assert_eq!(name_picture(-7, one(1)), first);
    }
}
