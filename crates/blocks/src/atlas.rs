//! A texture atlas: many small images packed into one image, with mip levels.
//!
//! Edition-neutral: it knows only keys and RGBA8 pixels. The layout is simple and deterministic
//! (shelf packing, a power-of-two size), and every image keeps a border of repeated edge texels so
//! that filtering and mip levels do not bleed a neighbour into it.

use std::collections::{BTreeMap, BTreeSet};

use crate::image::RgbaImage;
use crate::{ModelId, Registry};

/// The id of one texture in an [`Atlas`]; ids follow the sorted order of the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextureId(pub u32);

/// The place of one image in level 0 of the atlas, in pixels (without its border).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
}

/// A packed atlas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Atlas {
    /// Width of level 0 in pixels (a power of two).
    pub width: u32,
    /// Height of level 0 in pixels (a power of two).
    pub height: u32,
    /// The RGBA8 levels, level 0 first; level `n` is `max(width >> n, 1)` by `max(height >> n, 1)`.
    pub levels: Vec<Vec<u8>>,
    /// The id of every key.
    pub ids: BTreeMap<String, TextureId>,
    /// The place of every texture, indexed by id.
    pub places: Vec<Place>,
}

impl Atlas {
    /// The id of `key`, if it was added.
    pub fn id(&self, key: &str) -> Option<TextureId> {
        self.ids.get(key).copied()
    }

    /// The place of texture `id`.
    pub fn place(&self, id: TextureId) -> Place {
        self.places[id.0 as usize]
    }

    /// Maps the texel coordinate `(u, v)` of texture `id` (0 to its width and height) to atlas
    /// coordinates 0 to 1.
    pub fn uv(&self, id: TextureId, u: f32, v: f32) -> [f32; 2] {
        let p = self.place(id);
        [
            (p.x as f32 + u) / self.width as f32,
            (p.y as f32 + v) / self.height as f32,
        ]
    }

    /// The number of mip levels.
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }
}

struct Entry {
    key: String,
    w: u32,
    h: u32,
    pixels: Vec<u8>,
}

/// Collects images and packs them into an [`Atlas`].
#[derive(Default)]
pub struct AtlasBuilder {
    entries: Vec<Entry>,
}

/// The largest atlas side the layout tries.
const MAX_SIDE: u32 = 1 << 16;

impl AtlasBuilder {
    /// An empty builder.
    pub fn new() -> AtlasBuilder {
        AtlasBuilder::default()
    }

    /// Adds an image; fails on an empty image, a wrong pixel count or a key added before.
    pub fn add(
        &mut self,
        key: &str,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    ) -> Result<(), String> {
        if width == 0 || height == 0 {
            return Err(format!("{key}: the image is empty"));
        }
        if pixels.len() as u64 != u64::from(width) * u64::from(height) * 4 {
            return Err(format!(
                "{key}: the pixel count does not match {width} x {height}"
            ));
        }
        if self.entries.iter().any(|e| e.key == key) {
            return Err(format!("{key}: added twice"));
        }
        self.entries.push(Entry {
            key: key.to_string(),
            w: width,
            h: height,
            pixels,
        });
        Ok(())
    }

    /// The number of images added.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when no image was added.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Packs the images, each with a border of `pad` pixels, and builds the mip levels.
    ///
    /// Layout: images sorted by height, then width (both largest first), then key, placed on
    /// shelves. The width is the power of two (from the widest image up) whose result, with the
    /// height rounded up to a power of two, has the smallest area; ties go to the one closest to
    /// square, then to the narrower. The result does not depend on the order of `add` calls.
    ///
    /// Mip levels: each is a 2 x 2 box filter of the one above (see [`downsample`]). There are
    /// `floor(log2(smallest image side)) + 1` of them (5 for 16 texel images), so that the
    /// smallest image is still one texel at the last level; never more than the atlas can halve.
    /// With `pad` 4 the border only fully protects levels 0 to 2.
    pub fn build(mut self, pad: u32) -> Atlas {
        if self.entries.is_empty() {
            return Atlas {
                width: 1,
                height: 1,
                levels: vec![vec![0; 4]],
                ids: BTreeMap::new(),
                places: Vec::new(),
            };
        }
        // Ids follow the sorted keys.
        self.entries.sort_by(|a, b| a.key.cmp(&b.key));
        let ids: BTreeMap<String, TextureId> = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.key.clone(), TextureId(i as u32)))
            .collect();
        // Packing order: tallest first.
        let mut order: Vec<usize> = (0..self.entries.len()).collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (&self.entries[a], &self.entries[b]);
            b.h.cmp(&a.h)
                .then(b.w.cmp(&a.w))
                .then_with(|| a.key.cmp(&b.key))
        });
        let cells: Vec<(u32, u32)> = order
            .iter()
            .map(|&i| (self.entries[i].w + 2 * pad, self.entries[i].h + 2 * pad))
            .collect();

        let widest = cells.iter().map(|c| c.0).max().unwrap_or(1);
        let mut best: Option<Layout> = None;
        let mut width = widest.next_power_of_two();
        while width <= MAX_SIDE {
            let (spots, used) = shelf_pack(&cells, width);
            let height = used.next_power_of_two();
            let key = (u64::from(width) * u64::from(height), width.abs_diff(height));
            if best.as_ref().is_none_or(|b| key < b.key()) {
                best = Some(Layout {
                    width,
                    height,
                    spots,
                });
            }
            width *= 2;
        }
        let Layout {
            width,
            height,
            spots,
        } = best.expect("at least one width fits");

        let mut places = vec![
            Place {
                x: 0,
                y: 0,
                w: 0,
                h: 0
            };
            self.entries.len()
        ];
        let mut level0 = vec![0u8; width as usize * height as usize * 4];
        for (slot, &i) in order.iter().enumerate() {
            let e = &self.entries[i];
            let (cx, cy) = spots[slot];
            let id = ids[&e.key].0 as usize;
            places[id] = Place {
                x: cx + pad,
                y: cy + pad,
                w: e.w,
                h: e.h,
            };
            let (cw, ch) = cells[slot];
            for dy in 0..ch {
                let sy = dy.saturating_sub(pad).min(e.h - 1);
                for dx in 0..cw {
                    let sx = dx.saturating_sub(pad).min(e.w - 1);
                    let from = (sy as usize * e.w as usize + sx as usize) * 4;
                    let to = ((cy + dy) as usize * width as usize + (cx + dx) as usize) * 4;
                    level0[to..to + 4].copy_from_slice(&e.pixels[from..from + 4]);
                }
            }
        }

        let smallest = self.entries.iter().map(|e| e.w.min(e.h)).min().unwrap_or(1);
        let by_images = smallest.ilog2() + 1;
        let by_atlas = width.min(height).ilog2() + 1;
        let count = by_images.min(by_atlas);
        let mut levels = vec![level0];
        let (mut w, mut h) = (width, height);
        for _ in 1..count {
            let next = downsample(levels.last().expect("level 0 exists"), w, h);
            w = (w / 2).max(1);
            h = (h / 2).max(1);
            levels.push(next);
        }
        Atlas {
            width,
            height,
            levels,
            ids,
            places,
        }
    }
}

/// One way to lay out the cells.
struct Layout {
    width: u32,
    height: u32,
    /// The top left of every cell, in packing order.
    spots: Vec<(u32, u32)>,
}

impl Layout {
    /// The area, then the distance from a square; smaller is better.
    fn key(&self) -> (u64, u32) {
        (
            u64::from(self.width) * u64::from(self.height),
            self.width.abs_diff(self.height),
        )
    }
}

/// Places `cells` (width, height) left to right on shelves of `width`; returns the top left of
/// each cell and the used height. The first cell of a shelf is its tallest (cells are sorted).
fn shelf_pack(cells: &[(u32, u32)], width: u32) -> (Vec<(u32, u32)>, u32) {
    let mut spots = Vec::with_capacity(cells.len());
    let (mut x, mut y, mut shelf) = (0u32, 0u32, 0u32);
    for &(w, h) in cells {
        if x > 0 && x + w > width {
            y += shelf;
            x = 0;
            shelf = 0;
        }
        spots.push((x, y));
        x += w;
        shelf = shelf.max(h);
    }
    (spots, y + shelf)
}

/// One mip step: each texel of the result is the 2 x 2 block above it (the last row or column
/// repeats when a side is odd). Colour is weighted by alpha, so transparent texels do not darken
/// it (a fully transparent block averages its colours plainly); alpha is the plain average.
/// Both round to nearest. The result is `max(w / 2, 1)` by `max(h / 2, 1)`.
pub fn downsample(src: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity(nw as usize * nh as usize * 4);
    for y in 0..nh {
        for x in 0..nw {
            let xs = [(2 * x).min(w - 1), (2 * x + 1).min(w - 1)];
            let ys = [(2 * y).min(h - 1), (2 * y + 1).min(h - 1)];
            let mut texels = [[0u32; 4]; 4];
            for (n, (&sy, &sx)) in ys
                .iter()
                .flat_map(|sy| xs.iter().map(move |sx| (sy, sx)))
                .enumerate()
            {
                let at = (sy as usize * w as usize + sx as usize) * 4;
                for c in 0..4 {
                    texels[n][c] = u32::from(src[at + c]);
                }
            }
            let alpha_sum: u32 = texels.iter().map(|t| t[3]).sum();
            for c in 0..3 {
                let weighted = texels.iter().map(|t| t[c] * t[3]).sum::<u32>() + alpha_sum / 2;
                let value = weighted
                    .checked_div(alpha_sum)
                    .unwrap_or_else(|| (texels.iter().map(|t| t[c]).sum::<u32>() + 2) / 4);
                out.push(value as u8);
            }
            out.push(((alpha_sum + 2) / 4) as u8);
        }
    }
    out
}

/// The border, in pixels, around every image of the atlas.
pub const PAD: u32 = 4;

/// An atlas and the keys that could not be added to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldAtlas {
    /// The atlas of the textures that were read.
    pub atlas: Atlas,
    /// The keys that could not be read or decoded, sorted.
    pub missing: Vec<String>,
}

/// Every distinct non-empty face image key used by the models in `registry`, sorted.
pub fn model_image_keys(registry: &Registry) -> BTreeSet<String> {
    let all: Vec<ModelId> = (0..registry.len()).map(|i| ModelId(i as u32)).collect();
    models_image_keys(registry, &all)
}

/// Every distinct non-empty face image key used by `models`, sorted.
pub fn models_image_keys(registry: &Registry, models: &[ModelId]) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for &id in models {
        for part in &registry.get(id).parts {
            for face in part.model_faces() {
                if !face.image.is_empty() {
                    keys.insert(face.image.clone());
                }
            }
        }
    }
    keys
}

/// Packs the images `load` gives for `keys` into an atlas with [`PAD`] pixels of border; keys it
/// cannot give are listed in `missing`.
pub fn pack_images(
    keys: &BTreeSet<String>,
    load: &mut dyn FnMut(&str) -> Result<RgbaImage, String>,
) -> WorldAtlas {
    let mut builder = AtlasBuilder::new();
    let mut missing = Vec::new();
    for key in keys {
        match load(key) {
            Ok(img) => {
                if builder.add(key, img.width, img.height, img.pixels).is_err() {
                    missing.push(key.clone());
                }
            }
            Err(_) => missing.push(key.clone()),
        }
    }
    WorldAtlas {
        atlas: builder.build(PAD),
        missing,
    }
}

/// The atlas as an image: level 0.
pub fn level0_image(atlas: &Atlas) -> RgbaImage {
    RgbaImage {
        width: atlas.width,
        height: atlas.height,
        pixels: atlas.levels[0].clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Family, Material, Model, ModelFace, Opacity};
    use world::BlockState;

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        rgba.iter()
            .copied()
            .cycle()
            .take((w * h * 4) as usize)
            .collect()
    }

    fn sample() -> AtlasBuilder {
        let mut b = AtlasBuilder::new();
        for (i, (w, h)) in [
            (16, 16),
            (16, 16),
            (8, 8),
            (16, 48),
            (32, 32),
            (4, 16),
            (16, 16),
        ]
        .into_iter()
        .enumerate()
        {
            b.add(
                &format!("t{i}"),
                w,
                h,
                solid(w, h, [i as u8 * 30, 9, 9, 255]),
            )
            .unwrap();
        }
        b
    }

    #[test]
    fn places_stay_inside_and_do_not_overlap() {
        let pad = 4;
        let atlas = sample().build(pad);
        assert!(atlas.width.is_power_of_two() && atlas.height.is_power_of_two());
        assert_eq!(atlas.places.len(), 7);
        // Compare the padded cells.
        let cells: Vec<(u32, u32, u32, u32)> = atlas
            .places
            .iter()
            .map(|p| (p.x - pad, p.y - pad, p.x + p.w + pad, p.y + p.h + pad))
            .collect();
        for (i, a) in cells.iter().enumerate() {
            assert!(a.2 <= atlas.width && a.3 <= atlas.height);
            for b in &cells[i + 1..] {
                let apart = a.2 <= b.0 || b.2 <= a.0 || a.3 <= b.1 || b.3 <= a.1;
                assert!(apart, "{a:?} overlaps {b:?}");
            }
        }
        for (key, id) in &atlas.ids {
            let n: usize = key[1..].parse().unwrap();
            assert_eq!(id.0 as usize, n);
        }
    }

    #[test]
    fn border_repeats_the_edge_texels() {
        let mut b = AtlasBuilder::new();
        // 2 x 2: red, green / blue, white.
        let px = vec![
            255, 0, 0, 255, 0, 255, 0, 255, //
            0, 0, 255, 255, 255, 255, 255, 255,
        ];
        b.add("a", 2, 2, px).unwrap();
        let atlas = b.build(4);
        let p = atlas.place(atlas.id("a").unwrap());
        let at = |x: u32, y: u32| {
            let i = (y as usize * atlas.width as usize + x as usize) * 4;
            atlas.levels[0][i..i + 4].to_vec()
        };
        assert_eq!(at(p.x - 4, p.y - 4), [255, 0, 0, 255]);
        assert_eq!(at(p.x - 1, p.y), [255, 0, 0, 255]);
        assert_eq!(at(p.x + 5, p.y - 3), [0, 255, 0, 255]);
        assert_eq!(at(p.x + 2 + 3, p.y + 1 + 3), [255, 255, 255, 255]);
        assert_eq!(at(p.x, p.y + 4), [0, 0, 255, 255]);
        // Inside: the image itself.
        assert_eq!(at(p.x + 1, p.y), [0, 255, 0, 255]);
    }

    #[test]
    fn checker_mip_is_the_average() {
        let px = vec![
            0, 0, 0, 255, 255, 255, 255, 255, //
            255, 255, 255, 255, 0, 0, 0, 255,
        ];
        let mip = downsample(&px, 2, 2);
        assert_eq!(mip, [128, 128, 128, 255]);
    }

    #[test]
    fn mip_colour_is_weighted_by_alpha() {
        // One opaque red texel and three fully transparent blue ones: the colour stays red.
        let px = vec![
            200, 0, 0, 255, 0, 0, 255, 0, //
            0, 0, 255, 0, 0, 0, 255, 0,
        ];
        assert_eq!(downsample(&px, 2, 2), [200, 0, 0, 64]);
        // Half transparent: alpha averages, colour is the mean of the opaque ones.
        let px = vec![
            100, 0, 0, 255, 200, 0, 0, 255, //
            0, 255, 0, 0, 0, 255, 0, 0,
        ];
        assert_eq!(downsample(&px, 2, 2), [150, 0, 0, 128]);
        // Fully transparent: no division by zero.
        assert_eq!(downsample(&solid(2, 2, [8, 8, 8, 0]), 2, 2), [8, 8, 8, 0]);
    }

    #[test]
    fn levels_halve_down_to_the_smallest_image() {
        let atlas = sample().build(4);
        // The smallest image side is 4: 3 levels.
        assert_eq!(atlas.level_count(), 3);
        for (n, level) in atlas.levels.iter().enumerate() {
            let w = (atlas.width >> n).max(1) as usize;
            let h = (atlas.height >> n).max(1) as usize;
            assert_eq!(level.len(), w * h * 4);
        }
        let mut b = AtlasBuilder::new();
        b.add("a", 16, 16, solid(16, 16, [1, 2, 3, 255])).unwrap();
        assert_eq!(b.build(4).level_count(), 5);
    }

    #[test]
    fn same_input_same_bytes_in_any_order() {
        let one = sample().build(4);
        let two = sample().build(4);
        assert_eq!(one, two);
        let mut b = AtlasBuilder::new();
        let mut items: Vec<(String, u32, u32)> = [
            (16, 16),
            (16, 16),
            (8, 8),
            (16, 48),
            (32, 32),
            (4, 16),
            (16, 16),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (w, h))| (format!("t{i}"), w, h))
        .collect();
        items.reverse();
        for (key, w, h) in items {
            let i: u8 = key[1..].parse().unwrap();
            b.add(&key, w, h, solid(w, h, [i * 30, 9, 9, 255])).unwrap();
        }
        assert_eq!(b.build(4), one);
    }

    #[test]
    fn uv_and_lookup() {
        let atlas = sample().build(4);
        let id = atlas.id("t3").unwrap();
        let p = atlas.place(id);
        let [u, v] = atlas.uv(id, 0.0, 0.0);
        assert_eq!(u, p.x as f32 / atlas.width as f32);
        assert_eq!(v, p.y as f32 / atlas.height as f32);
        let [u, v] = atlas.uv(id, p.w as f32, p.h as f32);
        assert_eq!(u, (p.x + p.w) as f32 / atlas.width as f32);
        assert_eq!(v, (p.y + p.h) as f32 / atlas.height as f32);
        assert!(atlas.id("nope").is_none());
    }

    #[test]
    fn bad_input_and_empty_builder() {
        let mut b = AtlasBuilder::new();
        assert!(b.add("a", 0, 4, vec![]).is_err());
        assert!(b.add("a", 2, 2, vec![0; 15]).is_err());
        b.add("a", 1, 1, vec![0; 4]).unwrap();
        assert!(b.add("a", 1, 1, vec![0; 4]).is_err());
        let empty = AtlasBuilder::new().build(4);
        assert_eq!((empty.width, empty.height, empty.level_count()), (1, 1, 1));
    }

    #[test]
    fn keys_are_distinct_and_non_empty() {
        let mut registry = Registry::new();
        let faces = |a: &str, b: &str| [a, a, a, b, b, ""].map(ModelFace::new);
        let state = |n: &str| BlockState::new(format!("minecraft:{n}"), vec![]);
        registry.model(&state("a"), |_| {
            (
                Family::Cube,
                Model::cube(
                    faces("textures/blocks/x", "textures/blocks/y"),
                    Material::plain(Opacity::Opaque),
                ),
            )
        });
        registry.model(&state("b"), |_| {
            (
                Family::Cube,
                Model::cube(
                    faces("textures/blocks/y", "textures/blocks/z"),
                    Material::plain(Opacity::Opaque),
                ),
            )
        });
        let keys: Vec<String> = model_image_keys(&registry).into_iter().collect();
        assert_eq!(
            keys,
            [
                "textures/blocks/x",
                "textures/blocks/y",
                "textures/blocks/z"
            ]
        );
    }
}
