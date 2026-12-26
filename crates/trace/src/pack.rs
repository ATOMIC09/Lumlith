//! The tracer's tables as flat `u32` words, for the GPU tracer.
//!
//! The GPU reads exactly the numbers the CPU tracer uses, so they are packed once here and the
//! GPU only uploads the words. The pool is cut into at most 4 pages of `2^page_shift` bricks: 128 MiB
//! (the default binding limit of `wgpu`) as long as that holds the scene, more for larger scenes.
//!
//! All numbers are little-endian `u32` words. `f32` values are stored as their bits; `f64` values
//! as `f32` bits. A colour `[r, g, b]` is one word `r | g << 8 | b << 16`. Signed values are the
//! two's complement bits of an `i32`.
//!
//! # The `words` buffer
//!
//! ```text
//! 0                     magic 0x43525031
//! 1                     section count (9)
//! 2 + 2k, 3 + 2k        offset and length, in words from word 0, of section k (k = 0..9)
//! ```
//!
//! The sections follow the header (20 words), in this order:
//!
//! ```text
//! 0 scene (10 words)
//!     0..3   box size in cells (x, y, z)
//!     3..6   grid size in bricks (x, y, z)
//!     6..9   box minimum in blocks (i32 bits; the origin of cell and region coordinates)
//!     9      stored bricks (the pool holds this many bricks of 512 cells)
//! 1 top grid (grid x * y * z words, x fastest, then z, then y)
//!     0 empty; bit 31 set: uniform brick, scene id in the low 16 bits; else stored brick + 1
//! 2 models (2 words per model; entry i is scene id i + 1)
//!     0 first part (index into the part table)
//!     1 part count; bit 31 set: the parts are grouped, and the group records follow the model's
//!       last part in the part table
//! 3 parts (21 words per part)
//!     0      shape: 0 box, 1 quad, 2 liquid
//!     1      opacity: 0 opaque, 1 cutout, 2 blend
//!     2      medium: 0 none, 1 water, 2 lava
//!     3      flags: bit 0 shade_up, bit 1 emits
//!     4      coverage_k (f32)
//!     5      ior (f32)
//!     6      cast_scale (f32)
//!     7      first face (index into the face table)
//!     8      face mask: bit f set when face f of Face::ALL (up, down, north, south, east, west)
//!            is present; a quad has bit 0 set. Present faces follow each other in the face
//!            table in face order: face f is at first face + number of set bits below f.
//!     9..21  shape data, 1/16 block:
//!              box:    9..12 min (x, y, z), 12..15 max (x, y, z), the rest 0
//!              quad:   9..21 the four corners, 3 words each
//!              liquid: 9..13 heights (north-west, north-east, south-east, south-west),
//!                      13 flow present (0 or 1), 14..16 flow (x, z), the rest 0
//!     A group record takes a part's place in the table (no part number counts it):
//!     0      3     1 how many parts the group holds     9..12 min, 12..15 max of the box around
//!     them (f32, 1/16 block, padded); the rest is not read. The groups cover the model's parts in
//!     their order, so their counts add up to its part count.
//! 4 faces (12 words per face)
//!     0..4   texture place in the atlas: x, y, w, h in pixels; x = 0xFFFFFFFF (and y, w, h 0)
//!            for a face with no texture (drawn magenta)
//!     4..8   uv: u0, v0, u1, v1 (f32), in texels of a 16 texel image
//!     8      rotation: 0, 90, 180 or 270
//!     9      overlay: 0 or 1
//!     10     tint colour (the compiled colour of the tint)
//!     11     tint kind: 0 none, 1 grass, 2 foliage, 3 birch, 4 evergreen, 5 dry foliage,
//!            6 water, 7 fixed
//! 5 column tints
//!     0 present (0 or 1; when 0 the section has these 5 words only)
//!     1 origin x (i32)   2 origin z (i32)   3 width   4 depth
//!     then width * depth columns (x fastest) of 5 words:
//!       grass, foliage, dry foliage, water (colours), water coverage (f32)
//! 6 emitters
//!     0      emitter count n
//!     1..4   region grid (x, y, z)
//!     4      candidate list length L
//!     5      then n emitters of 4 words: cell x, y, z (relative to the box minimum), model index
//!            (model index + 1 is the scene id), in cell order (y, then z, then x)
//!            then, when n > 0, regions + 1 offsets (regions = grid x * y * z, ordered x fastest,
//!            then z, then y; the candidates of region r are list[offset r .. offset r + 1])
//!            then the list of L emitter indices
//! 7 model emit data
//!     0      emit face count m
//!     1      then per model (in model order) 4 words: first emit face, face count, emit area
//!            (f32), emit power (f32)
//!            then m emit faces of 3 words: part within the model, face (0 to 5 of Face::ALL, 6 for
//!            a quad), area in blocks squared (f32)
//! 8 reach lists (no words when the scene was packed without them, without aimed rays, without
//!   emitters or when they would make this buffer too large; the path then takes the candidates
//!   of section 6)
//!     bricks words (bricks = grid x * y * z of section 0, ordered as the top grid): the word of
//!     the brick's block, counted from the start of this section, 0 when nothing arrives there
//!     then the blocks of 49 words: per place of the brick (cell of 4 x 4 x 4 blocks, x fastest,
//!     then z, then y, times the direction 0 to 5: +x, -x, +y, -y, +z, -z) the word where its
//!     list starts, and the word where the last one ends
//!     then the lists of emitter indices (into section 6), each in cell order
//! ```
//!
//! # The brick pool
//!
//! `pool_pages` holds the cells of the stored bricks, two `u16` scene ids per word (cell `2i` in
//! the low half). A brick has 512 cells in the order `(y << 6) | (z << 3) | x` and so 256 words.
//! A page holds `2^17` bricks (`2^25` words, 128 MiB); the last page holds the rest. Stored brick
//! `b` is in page `b >> 17` at word `(b & (2^17 - 1)) * 256`. At most 4 pages.
//!
//! # The atlas
//!
//! `atlas` is `(width, height, bytes)`: level 0 as RGBA8, row after row, as the tracer samples it.

use blocks::atlas::Atlas;
use blocks::surface::{ColumnTint, ColumnTints, TintColours};
use blocks::{Face, Medium, ModelId, Opacity, Registry, Rgb, Tint};
use scene::BRICK_CELLS;

use crate::aim::{Emitter, EmitterIndex};
use crate::compiled::{CFace, CGroup, CModel, CPart, CShape, EFace, Tex, model};
use crate::reach::SLOTS;
use crate::walk::Tracer;

const MAGIC: u32 = 0x4352_5031;
/// In a model's part count word: the parts are grouped.
const GROUPED: u32 = 1 << 31;
/// The shape word of a group record.
const GROUP_SHAPE: u32 = 3;
const SECTIONS: usize = 9;
/// Words of the header.
pub const HEADER_WORDS: usize = 2 + 2 * SECTIONS;
/// Words of the scene section.
pub const SCENE_WORDS: usize = 10;
/// Words of a part.
pub const PART_WORDS: usize = 21;
/// Words of a face.
pub const FACE_WORDS: usize = 12;
/// The marker in the first word of a face that has no texture.
pub const NO_TEXTURE: u32 = u32::MAX;

const SEC_SCENE: usize = 0;
const SEC_TOP: usize = 1;
const SEC_MODELS: usize = 2;
const SEC_PARTS: usize = 3;
const SEC_FACES: usize = 4;
const SEC_COLUMNS: usize = 5;
const SEC_EMITTERS: usize = 6;
const SEC_EMIT_DATA: usize = 7;
const SEC_REACH: usize = 8;

/// The models, parts, faces and emit data sections of some models, as [`Tracer::pack`] writes
/// them; the part and face numbers count from the first of these models.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelWords {
    /// 2 words per model: first part, part count.
    pub models: Vec<u32>,
    /// [`PART_WORDS`] words per part; word 7 is its first face.
    pub parts: Vec<u32>,
    /// [`FACE_WORDS`] words per face; words 0 and 1 are the image's place in `atlas`.
    pub faces: Vec<u32>,
    /// 4 words per model: first emit face, emit face count, emit area (f32), emit power (f32).
    pub emit: Vec<u32>,
    /// 3 words per emit face: part within the model, face, area (f32).
    pub emit_faces: Vec<u32>,
}

impl ModelWords {
    /// True when the cells of model `i` of these (in order) give light that rays can be aimed at.
    pub fn emits(&self, i: usize) -> bool {
        let positive = |w: usize| {
            self.emit
                .get(i * 4 + w)
                .is_some_and(|&v| f32::from_bits(v) > 0.0)
        };
        positive(2) && positive(3)
    }
}

/// The words of the models `ids`, with texture places from `atlas` and the plain colours of `tints`.
pub fn model_words(
    registry: &Registry,
    ids: &[ModelId],
    atlas: &Atlas,
    tints: &TintColours,
) -> ModelWords {
    let mut out = ModelWords::default();
    for &id in ids {
        push_model(&model(registry.get(id), atlas, tints), &mut out);
    }
    out
}

fn push_model(m: &CModel, out: &mut ModelWords) {
    out.models.push((out.parts.len() / PART_WORDS) as u32);
    let grouped = if m.groups.is_empty() { 0 } else { GROUPED };
    out.models.push(m.parts.len() as u32 | grouped);
    for p in &m.parts {
        pack_part(p, &mut out.parts, &mut out.faces);
    }
    for g in &m.groups {
        let mut w = [0u32; PART_WORDS];
        w[0] = GROUP_SHAPE;
        w[1] = g.count;
        for k in 0..3 {
            w[9 + k] = g.min[k].to_bits();
            w[12 + k] = g.max[k].to_bits();
        }
        out.parts.extend(w);
    }
    push_emit(m, &mut out.emit, &mut out.emit_faces);
}

/// Appends the emit data of one model: its 4 words to `emit`, its emit faces to `faces`.
fn push_emit(m: &CModel, emit: &mut Vec<u32>, faces: &mut Vec<u32>) {
    emit.extend([
        (faces.len() / 3) as u32,
        m.emit_faces.len() as u32,
        (m.emit_area as f32).to_bits(),
        (m.emit_power as f32).to_bits(),
    ]);
    for f in &m.emit_faces {
        faces.extend([f.part, face_code(f.face), (f.area as f32).to_bits()]);
    }
}

/// The 5 words of a column's tints: grass, foliage, dry foliage, water, water coverage.
pub fn column_words(t: &ColumnTint) -> [u32; 5] {
    [
        rgb_word(t.grass),
        rgb_word(t.foliage),
        rgb_word(t.dry_foliage),
        rgb_word(t.water),
        t.water_coverage.to_bits(),
    ]
}

/// The smallest page shift: a page of `2^17` bricks is 128 MiB.
pub const MIN_PAGE_SHIFT: u32 = 17;
/// The largest page shift: a page of `2^20` bricks is 1 GiB. A page of `2^21` bricks would be
/// 2 GiB, one byte more than the largest storage binding `wgpu` offers (`2^31 - 1`).
pub const MAX_PAGE_SHIFT: u32 = 20;
/// Pages of the pool at most.
pub const MAX_PAGES: usize = 4;
/// The default storage buffer binding limit of `wgpu`, in bytes.
pub const MAX_BUFFER_BYTES: usize = 1 << 27;
const WORDS_PER_BRICK: usize = BRICK_CELLS / 2;
/// Bytes of the largest page; no buffer of [`Packed`] is larger.
pub const MAX_PAGE_BYTES: usize = (WORDS_PER_BRICK * 4) << MAX_PAGE_SHIFT;

/// The tables of a tracer as words; see the module documentation for the layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packed {
    /// The header and the sections.
    pub words: Vec<u32>,
    /// The brick pool, two cells per word, in pages of `2^page_shift` bricks.
    pub pool_pages: Vec<Vec<u32>>,
    /// The base 2 logarithm of the bricks in a page.
    pub page_shift: u32,
    /// Width, height and RGBA8 bytes of level 0 of the atlas.
    pub atlas: (u32, u32, Vec<u8>),
    /// Models packed.
    pub models: usize,
    /// Parts packed.
    pub parts: usize,
    /// Faces packed.
    pub faces: usize,
    /// Emitter cells packed.
    pub emitters: usize,
    /// The words of [`crate::sky_pictures`]; empty without the pictures.
    pub sky_pictures: Vec<u32>,
}

impl Packed {
    /// The words of section `k` (0 to 8), or an error when the header is damaged.
    pub fn section(&self, k: usize) -> Result<&[u32], String> {
        section(&self.words, k)
    }

    /// The scene id of cell `cell` (`(y << 6) | (z << 3) | x`) of stored brick `brick`.
    pub fn pool_cell(&self, brick: usize, cell: usize) -> u16 {
        let page = &self.pool_pages[brick >> self.page_shift];
        let in_page = brick & ((1 << self.page_shift) - 1);
        let word = page[in_page * WORDS_PER_BRICK + cell / 2];
        (word >> (16 * (cell & 1))) as u16
    }

    /// True when every buffer is within 128 MiB and the pool has at most 4 pages.
    pub fn fits_default_limits(&self) -> bool {
        let ok = |bytes: usize| bytes <= MAX_BUFFER_BYTES;
        ok(self.words.len() * 4)
            && self.pool_pages.len() <= MAX_PAGES
            && self.pool_pages.iter().all(|p| ok(p.len() * 4))
            && ok(self.atlas.2.len())
    }

    /// FNV-1a 64 over the words, then the pages, then the atlas bytes (little-endian words).
    pub fn checksum(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut eat = |bytes: &[u8]| {
            for &b in bytes {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        for w in self.words.iter().chain(self.pool_pages.iter().flatten()) {
            eat(&w.to_le_bytes());
        }
        eat(&self.atlas.2);
        h
    }
}

/// The sentence for a scene that is too large for the card, with the numbers behind it.
pub fn too_large(detail: &str) -> String {
    format!("This box holds more than the graphics card can take. Make it smaller. ({detail})")
}

/// The smallest page shift from [`MIN_PAGE_SHIFT`] up with which `stored` bricks need at most 4
/// pages; an error when even the largest page does not do.
pub fn page_shift(stored: usize) -> Result<u32, String> {
    (MIN_PAGE_SHIFT..=MAX_PAGE_SHIFT)
        .find(|&shift| stored.div_ceil(1 << shift) <= MAX_PAGES)
        .ok_or_else(|| {
            let mib = stored as u64 * (BRICK_CELLS as u64 * 2) / (1 << 20);
            too_large(&format!(
                "{stored} stored bricks, {mib} MiB; at most {MAX_PAGES} pages of {} MiB",
                MAX_PAGE_BYTES >> 20
            ))
        })
}

fn check_size(name: &str, bytes: usize, limit: usize) -> Result<(), String> {
    if bytes > limit {
        return Err(too_large(&format!(
            "{name} is {} MiB, more than the {} MiB limit",
            bytes >> 20,
            limit >> 20
        )));
    }
    Ok(())
}

fn section(words: &[u32], k: usize) -> Result<&[u32], String> {
    if words.len() < HEADER_WORDS || words[0] != MAGIC || words[1] as usize != SECTIONS {
        return Err("the word buffer has no valid header".to_string());
    }
    let (off, len) = (words[2 + 2 * k] as usize, words[3 + 2 * k] as usize);
    words
        .get(off..off + len)
        .ok_or_else(|| format!("section {k} lies outside the buffer"))
}

fn rgb_word(c: [u8; 3]) -> u32 {
    u32::from(c[0]) | u32::from(c[1]) << 8 | u32::from(c[2]) << 16
}

fn word_rgb(w: u32) -> [u8; 3] {
    [w as u8, (w >> 8) as u8, (w >> 16) as u8]
}

fn tint_code(t: Tint) -> u32 {
    match t {
        Tint::None => 0,
        Tint::Grass => 1,
        Tint::Foliage => 2,
        Tint::Birch => 3,
        Tint::Evergreen => 4,
        Tint::DryFoliage => 5,
        Tint::Water => 6,
        Tint::Fixed(_) => 7,
    }
}

fn tint_of(code: u32, colour: [u8; 3]) -> Result<Tint, String> {
    Ok(match code {
        0 => Tint::None,
        1 => Tint::Grass,
        2 => Tint::Foliage,
        3 => Tint::Birch,
        4 => Tint::Evergreen,
        5 => Tint::DryFoliage,
        6 => Tint::Water,
        7 => Tint::Fixed(Rgb(colour)),
        _ => return Err(format!("tint kind {code}")),
    })
}

fn pack_face(f: &CFace, out: &mut Vec<u32>) {
    match f.tex {
        Some(t) => out.extend([t.x, t.y, t.w, t.h]),
        None => out.extend([NO_TEXTURE, 0, 0, 0]),
    }
    out.extend(f.uv.map(f32::to_bits));
    out.push(u32::from(f.rotation));
    out.push(u32::from(f.overlay));
    out.push(rgb_word(f.tint));
    out.push(tint_code(f.kind));
}

/// Appends the present faces and returns their mask.
fn pack_faces(faces: &[Option<CFace>; 6], out: &mut Vec<u32>) -> u32 {
    let mut mask = 0;
    for (i, f) in faces.iter().enumerate() {
        if let Some(f) = f {
            mask |= 1 << i;
            pack_face(f, out);
        }
    }
    mask
}

fn pack_part(p: &CPart, parts: &mut Vec<u32>, faces: &mut Vec<u32>) {
    let mut w = [0u32; PART_WORDS];
    w[1] = match p.opacity {
        Opacity::Opaque => 0,
        Opacity::Cutout => 1,
        Opacity::Blend => 2,
    };
    w[2] = match p.medium {
        Medium::None => 0,
        Medium::Water => 1,
        Medium::Lava => 2,
    };
    w[3] = u32::from(p.shade_up) | u32::from(p.emits) << 1;
    w[4] = p.coverage_k.to_bits();
    w[5] = p.ior.to_bits();
    w[6] = p.cast_scale.to_bits();
    w[7] = (faces.len() / FACE_WORDS) as u32;
    match &p.shape {
        CShape::Box {
            min,
            max,
            faces: fs,
        } => {
            w[0] = 0;
            w[8] = pack_faces(fs, faces);
            for k in 0..3 {
                w[9 + k] = min[k].to_bits();
                w[12 + k] = max[k].to_bits();
            }
        }
        CShape::Quad { corners, face } => {
            w[0] = 1;
            w[8] = 1;
            pack_face(face, faces);
            for (c, corner) in corners.iter().enumerate() {
                for k in 0..3 {
                    w[9 + 3 * c + k] = corner[k].to_bits();
                }
            }
        }
        CShape::Liquid {
            heights,
            flow,
            faces: fs,
        } => {
            w[0] = 2;
            w[8] = pack_faces(fs, faces);
            for k in 0..4 {
                w[9 + k] = heights[k].to_bits();
            }
            if let Some(f) = flow {
                w[13] = 1;
                w[14] = f[0].to_bits();
                w[15] = f[1].to_bits();
            }
        }
    }
    parts.extend(w);
}

fn face_code(f: Option<Face>) -> u32 {
    f.map_or(6, |f| f.index() as u32)
}

impl Tracer<'_> {
    /// Packs the scene, models, atlas, column tints, emitters and lamp lists as words; see the
    /// module documentation. The pages are as small as the scene allows (see [`page_shift`]). An
    /// error when the scene is too large for any card.
    pub fn pack(&self) -> Result<Packed, String> {
        self.pack_paged(page_shift(self.scene.pool().len() / BRICK_CELLS)?)
    }

    /// Like [`Tracer::pack`] without the lamp lists of the aimed rays, which take time to make,
    /// for pictures that are not path traced.
    pub fn pack_without_lists(&self) -> Result<Packed, String> {
        let shift = page_shift(self.scene.pool().len() / BRICK_CELLS)?;
        self.pack_with(shift, false, MAX_PAGE_BYTES)
    }

    /// Like [`Tracer::pack`] with a word buffer of at most `limit` bytes, so that tests can leave
    /// the lamp lists out.
    #[doc(hidden)]
    pub fn pack_limited(&self, limit: usize) -> Result<Packed, String> {
        let shift = page_shift(self.scene.pool().len() / BRICK_CELLS)?;
        self.pack_with(shift, true, limit)
    }

    /// Like [`Tracer::pack`] with pages of `2^shift` bricks, so that tests can compare page sizes.
    #[doc(hidden)]
    pub fn pack_paged(&self, shift: u32) -> Result<Packed, String> {
        self.pack_with(shift, true, MAX_PAGE_BYTES)
    }

    fn pack_with(&self, shift: u32, lists: bool, limit: usize) -> Result<Packed, String> {
        let scene = self.scene;
        let stored = scene.pool().len() / BRICK_CELLS;
        let pages = stored.div_ceil(1 << shift);
        if shift > MAX_PAGE_SHIFT || pages > MAX_PAGES {
            return Err(format!("{stored} bricks do not fit pages of 2^{shift}"));
        }

        let mut head = Vec::with_capacity(SCENE_WORDS);
        head.extend(scene.size().map(|s| s as u32));
        head.extend(scene.grid().map(|s| s as u32));
        head.extend(scene.bbox().min.map(|m| m as u32));
        head.push(stored as u32);

        let mut tables = ModelWords::default();
        for m in &self.models {
            push_model(m, &mut tables);
        }
        let ModelWords {
            models,
            parts,
            faces,
            emit,
            emit_faces,
        } = tables;

        let mut columns = vec![0u32; 5];
        if let Some(c) = &self.columns {
            columns[0] = 1;
            columns[1] = c.origin_x as u32;
            columns[2] = c.origin_z as u32;
            columns[3] = c.width as u32;
            columns[4] = c.depth as u32;
            for t in &c.columns {
                columns.extend(column_words(t));
            }
        }

        let ix = &self.emitters;
        let list_len: usize = ix.near.iter().map(Vec::len).sum();
        let mut emitters = vec![ix.emitters.len() as u32];
        emitters.extend(ix.grid.map(|g| g as u32));
        emitters.push(list_len as u32);
        for e in &ix.emitters {
            emitters.extend(e.cell.map(|c| c as u32));
            emitters.push(e.model);
        }
        if !ix.emitters.is_empty() {
            let mut at = 0u32;
            emitters.push(0);
            for r in &ix.near {
                at += r.len() as u32;
                emitters.push(at);
            }
            emitters.extend(ix.near.iter().flatten());
        }

        let mut emit_data = vec![(emit_faces.len() / 3) as u32];
        emit_data.extend(emit);
        emit_data.extend(emit_faces);

        let reach = if lists && self.aims() {
            self.reach().words.clone()
        } else {
            Vec::new()
        };

        let mut sections: [Vec<u32>; SECTIONS] = [
            head,
            scene.top().to_vec(),
            models,
            parts,
            faces,
            columns,
            emitters,
            emit_data,
            reach,
        ];
        let mut total = HEADER_WORDS + sections.iter().map(Vec::len).sum::<usize>();
        // The lamp lists only spare noise: a scene too large with them goes without.
        if total * 4 > limit {
            total -= sections[SEC_REACH].len();
            sections[SEC_REACH].clear();
        }
        check_size("the word buffer", total * 4, limit)?;
        let mut words = Vec::with_capacity(total);
        words.extend([MAGIC, SECTIONS as u32]);
        let mut off = HEADER_WORDS;
        for s in &sections {
            words.extend([off as u32, s.len() as u32]);
            off += s.len();
        }
        for s in &sections {
            words.extend_from_slice(s);
        }

        let pool_pages: Vec<Vec<u32>> = scene
            .pool()
            .chunks(BRICK_CELLS << shift)
            .map(|page| {
                page.chunks(2)
                    .map(|c| u32::from(c[0]) | u32::from(c[1]) << 16)
                    .collect()
            })
            .collect();
        debug_assert_eq!(pool_pages.len(), pages);

        let a: &Atlas = self.atlas;
        check_size("the atlas", a.levels[0].len(), MAX_BUFFER_BYTES)?;
        Ok(Packed {
            words,
            pool_pages,
            page_shift: shift,
            atlas: (a.width, a.height, a.levels[0].clone()),
            models: self.models.len(),
            parts: self.models.iter().map(|m| m.parts.len()).sum(),
            faces: sections[SEC_FACES].len() / FACE_WORDS,
            emitters: ix.emitters.len(),
            sky_pictures: self.sky_pictures.clone(),
        })
    }

    /// Unpacks `packed` and compares it with this tracer's own data; the first difference is the
    /// error. f64 fields compare after `as f32`.
    pub fn check_packed(&self, packed: &Packed) -> Result<(), String> {
        let u = unpack_tables(packed)?;
        let scene = self.scene;
        if u.size != scene.size() || u.grid != scene.grid() || u.min != scene.bbox().min {
            return Err("the scene header differs".to_string());
        }
        if u.stored != scene.pool().len() / BRICK_CELLS {
            return Err("the stored brick count differs".to_string());
        }
        if u.top != scene.top() {
            return Err("the top grid differs".to_string());
        }
        if u.models.len() != self.models.len() {
            return Err("the model count differs".to_string());
        }
        for (i, (a, b)) in u.models.iter().zip(&self.models).enumerate() {
            if *a != quantised(b) {
                return Err(format!("model {i} differs"));
            }
        }
        if u.columns != self.columns {
            return Err("the column tints differ".to_string());
        }
        if u.emitters != self.emitters {
            return Err("the emitters differ".to_string());
        }
        // A scene packed without lists has none to compare.
        if !u.reach.is_empty() && u.reach != self.reach().words {
            return Err("the reach lists differ".to_string());
        }
        let expect = u.stored.div_ceil(1 << packed.page_shift);
        if packed.pool_pages.len() != expect {
            return Err("the page count differs".to_string());
        }
        for (page, cells) in packed
            .pool_pages
            .iter()
            .zip(scene.pool().chunks(BRICK_CELLS << packed.page_shift))
        {
            if page.len() != cells.len() / 2 {
                return Err("a page has the wrong length".to_string());
            }
            for (w, c) in page.iter().zip(cells.chunks(2)) {
                if *w != u32::from(c[0]) | u32::from(c[1]) << 16 {
                    return Err("a pool word differs".to_string());
                }
            }
        }
        let a = self.atlas;
        if packed.atlas.0 != a.width || packed.atlas.1 != a.height || packed.atlas.2 != a.levels[0]
        {
            return Err("the atlas differs".to_string());
        }
        Ok(())
    }
}

/// The model as the words keep it: the f64 emit fields rounded to f32.
fn quantised(m: &CModel) -> CModel {
    let q = |x: f64| f64::from(x as f32);
    CModel {
        parts: m.parts.clone(),
        groups: m.groups.clone(),
        emit_faces: m
            .emit_faces
            .iter()
            .map(|f| EFace {
                area: q(f.area),
                ..*f
            })
            .collect(),
        emit_area: q(m.emit_area),
        emit_power: q(m.emit_power),
    }
}

/// What the words hold, rebuilt.
#[derive(Debug)]
pub struct Unpacked {
    /// The box size in cells.
    pub size: [usize; 3],
    /// The grid size in bricks.
    pub grid: [usize; 3],
    /// The box minimum in blocks.
    pub min: [i32; 3],
    /// The number of stored bricks.
    pub stored: usize,
    /// The top grid.
    pub top: Vec<u32>,
    /// The scene id of every cell of the stored bricks, 512 per brick.
    pub pool: Vec<u16>,
    /// The models in scene id order (f64 fields widened from f32).
    pub(crate) models: Vec<CModel>,
    /// The column tints, if the tracer had them.
    pub columns: Option<ColumnTints>,
    /// The emitter cells and candidate lists.
    pub(crate) emitters: EmitterIndex,
    /// The words of the lamp lists of the aimed rays; empty when the words have none.
    pub(crate) reach: Vec<u32>,
}

/// Rebuilds the tables from the words and pages.
pub fn unpack(packed: &Packed) -> Result<Unpacked, String> {
    let mut u = unpack_tables(packed)?;
    let mut pool = Vec::with_capacity(u.stored * BRICK_CELLS);
    for w in packed.pool_pages.iter().flatten() {
        pool.push(*w as u16);
        pool.push((*w >> 16) as u16);
    }
    if pool.len() != u.stored * BRICK_CELLS {
        return Err("the pool has the wrong length".to_string());
    }
    u.pool = pool;
    Ok(u)
}

/// Everything but the pool.
fn unpack_tables(packed: &Packed) -> Result<Unpacked, String> {
    let w = &packed.words;
    let head = section(w, SEC_SCENE)?;
    if head.len() != SCENE_WORDS {
        return Err("the scene section has the wrong length".to_string());
    }
    let size = [0, 1, 2].map(|k| head[k] as usize);
    let grid = [0, 1, 2].map(|k| head[3 + k] as usize);
    let min = [0, 1, 2].map(|k| head[6 + k] as i32);
    let stored = head[9] as usize;
    let top = section(w, SEC_TOP)?.to_vec();

    let model_words = section(w, SEC_MODELS)?;
    let part_words = section(w, SEC_PARTS)?;
    let face_words = section(w, SEC_FACES)?;
    let emit = section(w, SEC_EMIT_DATA)?;
    let n = model_words.len() / 2;
    let m = *emit.first().ok_or("no emit data")? as usize;
    if emit.len() != 1 + 4 * n + 3 * m {
        return Err("the emit data has the wrong length".to_string());
    }
    let mut models = Vec::with_capacity(n);
    for i in 0..n {
        let first = model_words[2 * i] as usize;
        let count = (model_words[2 * i + 1] & !GROUPED) as usize;
        let mut groups = Vec::new();
        if model_words[2 * i + 1] & GROUPED != 0 {
            let mut covered = 0;
            while covered < count {
                let at = (first + count + groups.len()) * PART_WORDS;
                let g = part_words
                    .get(at..at + PART_WORDS)
                    .filter(|g| g[0] == GROUP_SHAPE && g[1] > 0)
                    .ok_or("a group record is missing")?;
                covered += g[1] as usize;
                groups.push(CGroup {
                    min: [9, 10, 11].map(|k| f32::from_bits(g[k])),
                    max: [12, 13, 14].map(|k| f32::from_bits(g[k])),
                    count: g[1],
                });
            }
        }
        let parts = (first..first + count)
            .map(|p| {
                let at = p * PART_WORDS;
                let slice = part_words
                    .get(at..at + PART_WORDS)
                    .ok_or("a part lies outside the table")?;
                read_part(slice, face_words)
            })
            .collect::<Result<Vec<_>, String>>()?;
        let rec = &emit[1 + 4 * i..5 + 4 * i];
        let (ef_first, ef_count) = (rec[0] as usize, rec[1] as usize);
        let base = 1 + 4 * n;
        let emit_faces = (ef_first..ef_first + ef_count)
            .map(|k| {
                let r = emit
                    .get(base + 3 * k..base + 3 * k + 3)
                    .ok_or("an emit face lies outside the table")?;
                let face = match r[1] {
                    6 => None,
                    c => Some(*Face::ALL.get(c as usize).ok_or("emit face code")?),
                };
                Ok(EFace {
                    part: r[0],
                    face,
                    area: f64::from(f32::from_bits(r[2])),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        models.push(CModel {
            parts,
            groups,
            emit_faces,
            emit_area: f64::from(f32::from_bits(rec[2])),
            emit_power: f64::from(f32::from_bits(rec[3])),
        });
    }

    let c = section(w, SEC_COLUMNS)?;
    let columns = if c.len() < 5 || c[0] == 0 {
        None
    } else {
        let (width, depth) = (c[3] as usize, c[4] as usize);
        if c.len() != 5 + 5 * width * depth {
            return Err("the column tints have the wrong length".to_string());
        }
        Some(ColumnTints {
            origin_x: c[1] as i32,
            origin_z: c[2] as i32,
            width,
            depth,
            columns: c[5..]
                .chunks(5)
                .map(|t| ColumnTint {
                    grass: word_rgb(t[0]),
                    foliage: word_rgb(t[1]),
                    dry_foliage: word_rgb(t[2]),
                    water: word_rgb(t[3]),
                    water_coverage: f32::from_bits(t[4]),
                })
                .collect(),
        })
    };

    let e = section(w, SEC_EMITTERS)?;
    if e.len() < 5 {
        return Err("the emitter section is too short".to_string());
    }
    let count = e[0] as usize;
    let egrid = [1, 2, 3].map(|k| i64::from(e[k]));
    let list_len = e[4] as usize;
    let emitters: Vec<Emitter> = e
        .get(5..5 + 4 * count)
        .ok_or("the emitters lie outside the section")?
        .chunks(4)
        .map(|r| Emitter {
            cell: [i64::from(r[0]), i64::from(r[1]), i64::from(r[2])],
            model: r[3],
        })
        .collect();
    let mut near = Vec::new();
    if count > 0 {
        let regions = (egrid[0] * egrid[1] * egrid[2]) as usize;
        let at = 5 + 4 * count;
        let offsets = e
            .get(at..at + regions + 1)
            .ok_or("the region offsets lie outside the section")?;
        let list = e
            .get(at + regions + 1..at + regions + 1 + list_len)
            .ok_or("the candidate list lies outside the section")?;
        for r in 0..regions {
            near.push(list[offsets[r] as usize..offsets[r + 1] as usize].to_vec());
        }
    }
    let reach = section(w, SEC_REACH)?.to_vec();
    if !reach.is_empty() {
        let bricks = grid[0] * grid[1] * grid[2];
        let blocks = reach
            .get(..bricks)
            .ok_or("the brick words lie outside the section")?;
        for &b in blocks.iter().filter(|&&b| b != 0) {
            let block = reach
                .get(b as usize..b as usize + SLOTS + 1)
                .ok_or("a block of lists lies outside the section")?;
            if block.windows(2).any(|o| o[0] > o[1]) || block[SLOTS] as usize > reach.len() {
                return Err("a lamp list lies outside the section".to_string());
            }
        }
    }
    Ok(Unpacked {
        size,
        grid,
        min,
        stored,
        top,
        pool: Vec::new(),
        models,
        columns,
        emitters: EmitterIndex {
            emitters,
            grid: egrid,
            near,
        },
        reach,
    })
}

fn read_face(f: &[u32]) -> Result<CFace, String> {
    let colour = word_rgb(f[10]);
    Ok(CFace {
        tex: (f[0] != NO_TEXTURE).then_some(Tex {
            x: f[0],
            y: f[1],
            w: f[2],
            h: f[3],
        }),
        uv: [0, 1, 2, 3].map(|k| f32::from_bits(f[4 + k])),
        rotation: f[8] as u16,
        overlay: f[9] != 0,
        tint: colour,
        kind: tint_of(f[11], colour)?,
    })
}

fn read_faces(face_words: &[u32], first: usize, mask: u32) -> Result<[Option<CFace>; 6], String> {
    let mut out: [Option<CFace>; 6] = Default::default();
    let mut next = first;
    for (i, slot) in out.iter_mut().enumerate() {
        if mask >> i & 1 != 0 {
            let at = next * FACE_WORDS;
            let f = face_words
                .get(at..at + FACE_WORDS)
                .ok_or("a face lies outside the table")?;
            *slot = Some(read_face(f)?);
            next += 1;
        }
    }
    Ok(out)
}

fn read_part(p: &[u32], face_words: &[u32]) -> Result<CPart, String> {
    let f = |k: usize| f32::from_bits(p[k]);
    let first = p[7] as usize;
    let shape = match p[0] {
        0 => CShape::Box {
            min: [f(9), f(10), f(11)],
            max: [f(12), f(13), f(14)],
            faces: read_faces(face_words, first, p[8])?,
        },
        1 => {
            let at = first * FACE_WORDS;
            let face = face_words
                .get(at..at + FACE_WORDS)
                .ok_or("a face lies outside the table")?;
            CShape::Quad {
                corners: std::array::from_fn(|c| std::array::from_fn(|k| f(9 + 3 * c + k))),
                face: read_face(face)?,
            }
        }
        2 => CShape::Liquid {
            heights: [f(9), f(10), f(11), f(12)],
            flow: (p[13] != 0).then(|| [f(14), f(15)]),
            faces: read_faces(face_words, first, p[8])?,
        },
        k => return Err(format!("shape kind {k}")),
    };
    Ok(CPart {
        shape,
        opacity: match p[1] {
            0 => Opacity::Opaque,
            1 => Opacity::Cutout,
            2 => Opacity::Blend,
            k => return Err(format!("opacity {k}")),
        },
        medium: match p[2] {
            0 => Medium::None,
            1 => Medium::Water,
            2 => Medium::Lava,
            k => return Err(format!("medium {k}")),
        },
        coverage_k: f(4),
        shade_up: p[3] & 1 != 0,
        ior: f(5),
        emits: p[3] & 2 != 0,
        cast_scale: f(6),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use blocks::atlas::AtlasBuilder;
    use blocks::surface::TintColours;
    use blocks::{
        Context, Family, Material, Model, ModelFace, Part, Registry, Shape, cross, model_of,
    };
    use scene::{Cell, CellModel, CellModels, CellRules, RenderBox, Scene};
    use world::{
        Biomes, BlockState, Bounds, Chunk, ChunkPos, Dimension, Section, SectionLayer, WorldError,
        WorldSource,
    };

    struct Tiny(Chunk);

    impl WorldSource for Tiny {
        fn dimensions(&self) -> Vec<Dimension> {
            vec![Dimension::Overworld]
        }
        fn chunks(&self, _: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
            Ok(vec![self.0.pos])
        }
        fn read_chunk(&self, _: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
            Ok((pos == self.0.pos).then(|| self.0.clone()))
        }
        fn bounds(&self, _: Dimension) -> Result<Option<Bounds>, WorldError> {
            Ok(Some(Bounds {
                min: self.0.pos,
                max: self.0.pos,
                min_y: 0,
                max_y: 16,
            }))
        }
    }

    struct Rules;

    impl CellRules for Rules {
        fn needs_context(&self, _: &BlockState) -> bool {
            false
        }
        fn context<'a>(
            &self,
            _: [i32; 3],
            _: &BlockState,
            _: Option<&BlockState>,
            _: &dyn Fn(i32, i32, i32) -> Cell<'a>,
        ) -> Context {
            Context::NONE
        }
    }

    struct Cells(Registry);

    impl CellModels for Cells {
        fn rules(&self) -> &dyn CellRules {
            &Rules
        }
        fn model(&mut self, l0: &BlockState, _: Option<&BlockState>, _: Context) -> CellModel {
            let id = self.0.model(l0, |s| (Family::Cube, model_named(&s.name)));
            CellModel {
                id,
                fallback: false,
            }
        }
    }

    fn face(image: &str, tint: Tint) -> ModelFace {
        let mut f = ModelFace::new(image);
        f.tint = tint;
        f
    }

    fn six(f: ModelFace) -> [Option<ModelFace>; 6] {
        Face::ALL.map(|_| Some(f.clone()))
    }

    fn model_named(name: &str) -> Model {
        let plain = |o| Material::plain(o);
        match name {
            "t:cube" => Model::cube(
                Face::ALL.map(|_| face("green", Tint::Grass)),
                plain(Opacity::Opaque),
            ),
            // One face with an empty image, one with an image that is not in the atlas.
            "t:glass" => {
                let mut faces = six(face("green", Tint::None));
                faces[0] = Some(face("", Tint::None));
                faces[1] = Some(face("not_in_atlas", Tint::None));
                faces[2] = None;
                let mut m = plain(Opacity::Blend);
                m.ior = 1.5;
                Model {
                    parts: vec![Part::boxed([0.0; 3], [16.0; 3], faces, m)],
                    fallback: false,
                }
            }
            "t:leaves" => {
                let mut f = face("green", Tint::Foliage);
                f.overlay = Some(Rgb([1, 2, 3]));
                f.rotation = 90;
                f.uv = [1.5, 2.5, 9.0, 12.25];
                Model::cube(Face::ALL.map(|_| f.clone()), plain(Opacity::Cutout))
            }
            "t:cross" => {
                let mut m = plain(Opacity::Cutout);
                m.shade_up = true;
                model_of(cross(12.0, &face("green", Tint::DryFoliage)), m)
            }
            "t:water" => {
                let mut m = plain(Opacity::Blend);
                m.medium = Medium::Water;
                m.ior = 1.33;
                let mut faces = six(face("green", Tint::Water));
                faces[1] = None;
                model_of(
                    [Shape::Liquid {
                        heights: [14.0, 13.5, 12.0, 14.25],
                        flow: Some([0.6, -0.8]),
                        faces,
                    }],
                    m,
                )
            }
            "t:lava" => {
                let mut m = plain(Opacity::Opaque);
                m.medium = Medium::Lava;
                model_of(
                    [Shape::Liquid {
                        heights: [16.0; 4],
                        flow: None,
                        faces: six(face("green", Tint::Fixed(Rgb([9, 8, 7])))),
                    }],
                    m,
                )
            }
            "t:lamp" => {
                // One emitting box and one quad that does not emit.
                let mut lit = plain(Opacity::Opaque);
                lit.emission = 15.0;
                let lamp = Part::boxed_placed(
                    [4.0, 0.0, 4.0],
                    [12.0, 10.0, 12.0],
                    six(face("green", Tint::None)),
                    lit,
                );
                let mut model = model_of(cross(8.0, &face("green", Tint::None)), lit);
                model.parts.truncate(1);
                model.parts.insert(0, lamp);
                model.parts[1].material.emission = 0.0;
                model
            }
            _ => Model::air(),
        }
    }

    fn atlas() -> Atlas {
        let mut b = AtlasBuilder::new();
        let green: Vec<u8> = [10u8, 200, 30, 255].repeat(256);
        b.add("green", 16, 16, green).unwrap();
        b.build(4)
    }

    /// A 16 x 16 x 16 box: scattered blocks in the first brick, a uniform brick of cubes.
    fn scene_and_registry() -> (Scene, Registry) {
        let names = [
            "minecraft:air",
            "t:cube",
            "t:glass",
            "t:leaves",
            "t:cross",
            "t:water",
            "t:lava",
            "t:lamp",
        ];
        let mut indices = vec![0u16; 4096];
        for (i, slot) in indices.iter_mut().enumerate().take(8) {
            *slot = i as u16;
        }
        for y in 8..16 {
            for z in 8..16 {
                for x in 8..16 {
                    indices[(y << 8) | (z << 4) | x] = 1;
                }
            }
        }
        // More blocks at other places of the first brick and the lamp in a second brick.
        indices[(1 << 8) | (2 << 4) | 3] = 7;
        indices[(3 << 8) | (4 << 4) | 12] = 7;
        indices[(2 << 8) | (9 << 4)] = 5;
        let layer = SectionLayer {
            palette: names.iter().map(|n| BlockState::new(*n, vec![])).collect(),
            indices,
        };
        let chunk = Chunk {
            pos: ChunkPos { x: 0, z: 0 },
            dimension: Dimension::Overworld,
            sections: vec![Section {
                y: 0,
                layers: vec![layer],
            }],
            biomes: Biomes {
                palette: vec!["minecraft:plains".to_string()],
                columns: vec![0; 256],
            },
        };
        let bbox = RenderBox::new(Dimension::Overworld, [0, 0, 0], [16, 16, 16]).unwrap();
        let mut cells = Cells(Registry::new());
        let (scene, _) = scene::build(&Tiny(chunk), bbox, &mut cells).unwrap();
        (scene, cells.0)
    }

    fn columns() -> ColumnTints {
        let base = TintColours::default();
        let columns = (0..12u8)
            .map(|i| {
                let mut c = ColumnTint::of(&base);
                c.grass = [i, 2 * i, 3 * i];
                c.water_coverage = 0.25 + f32::from(i) / 32.0;
                c
            })
            .collect();
        ColumnTints {
            origin_x: -2,
            origin_z: -3,
            width: 4,
            depth: 3,
            columns,
        }
    }

    /// Checks every table of `tracer` against its unpacked words, field by field.
    fn assert_round_trip(tracer: &Tracer<'_>, packed: &Packed) {
        tracer.check_packed(packed).unwrap();
        let u = unpack(packed).unwrap();
        let scene = tracer.scene;
        assert_eq!(
            (u.size, u.grid, u.min),
            (scene.size(), scene.grid(), scene.bbox().min)
        );
        assert_eq!(u.top, scene.top());
        assert_eq!(u.pool, scene.pool());
        assert_eq!(u.models.len(), tracer.models.len());
        for (a, b) in u.models.iter().zip(&tracer.models) {
            assert_eq!(a.parts, b.parts);
            assert_eq!(a.emit_faces.len(), b.emit_faces.len());
            for (x, y) in a.emit_faces.iter().zip(&b.emit_faces) {
                assert_eq!((x.part, x.face), (y.part, y.face));
                assert_eq!(x.area as f32, y.area as f32);
            }
            assert_eq!(a.emit_area as f32, b.emit_area as f32);
            assert_eq!(a.emit_power as f32, b.emit_power as f32);
        }
        assert_eq!(u.columns, tracer.columns);
        assert_eq!(u.emitters, tracer.emitters);
        // The pool read back through the pages gives every cell of the scene.
        let [sx, sy, sz] = scene.size();
        for y in 0..sy {
            for z in 0..sz {
                for x in 0..sx {
                    let (bx, by, bz) = (x / 8, y / 8, z / 8);
                    let entry = u.top[(by * u.grid[2] + bz) * u.grid[0] + bx];
                    let id = if entry == 0 {
                        0
                    } else if entry & (1 << 31) != 0 {
                        (entry & 0xffff) as u16
                    } else {
                        let cell = ((y % 8) << 6) | ((z % 8) << 3) | (x % 8);
                        packed.pool_cell(entry as usize - 1, cell)
                    };
                    assert_eq!(id, scene.cell(x as i32, y as i32, z as i32), "{x} {y} {z}");
                }
            }
        }
        let a = tracer.atlas;
        assert_eq!(packed.atlas, (a.width, a.height, a.levels[0].clone()));
    }

    #[test]
    fn synthetic_scene_round_trips() {
        let (scene, registry) = scene_and_registry();
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
            .with_column_tints(columns());
        let packed = tracer.pack().unwrap();
        assert_round_trip(&tracer, &packed);
        assert!(packed.fits_default_limits());

        // The scene covers what the task asks for.
        let parts: Vec<&CPart> = tracer.models.iter().flat_map(|m| &m.parts).collect();
        let kind = |p: &&CPart| match p.shape {
            CShape::Box { .. } => 0,
            CShape::Quad { .. } => 1,
            CShape::Liquid { .. } => 2,
        };
        for k in 0..3 {
            assert!(parts.iter().any(|p| kind(p) == k), "shape {k}");
        }
        for o in [Opacity::Opaque, Opacity::Cutout, Opacity::Blend] {
            assert!(parts.iter().any(|p| p.opacity == o), "{o:?}");
        }
        for m in [Medium::None, Medium::Water, Medium::Lava] {
            assert!(parts.iter().any(|p| p.medium == m), "{m:?}");
        }
        assert!(parts.iter().any(|p| p.shade_up && p.ior == 0.0));
        let faces: Vec<&CFace> = parts
            .iter()
            .flat_map(|p| match &p.shape {
                CShape::Box { faces, .. } | CShape::Liquid { faces, .. } => {
                    faces.iter().flatten().collect::<Vec<_>>()
                }
                CShape::Quad { face, .. } => vec![face],
            })
            .collect();
        assert!(faces.iter().any(|f| f.tex.is_none()));
        assert!(faces.iter().any(|f| f.tex.is_some() && f.overlay));
        assert!(faces.iter().any(|f| matches!(f.kind, Tint::Fixed(_))));
        assert!(!tracer.emitters.is_empty());
        assert!(tracer.models.iter().any(|m| !m.emit_faces.is_empty()));
        assert!(packed.emitters >= 2 && packed.pool_pages.len() == 1);
    }

    #[test]
    fn a_tracer_without_column_tints_or_emitters_round_trips() {
        let (scene, registry) = scene_and_registry();
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        let packed = tracer.pack().unwrap();
        assert_round_trip(&tracer, &packed);
        assert_eq!(unpack(&packed).unwrap().columns, None);

        // One cube in one cell: no emitters.
        let mut r = Registry::new();
        let id = r.model(&BlockState::new("t:cube", vec![]), |s| {
            (Family::Cube, model_named(&s.name))
        });
        let one = Scene::single(id);
        let tracer = Tracer::new(&one, &r, &atlas, &TintColours::default());
        assert!(tracer.emitters.is_empty());
        let packed = tracer.pack().unwrap();
        assert_round_trip(&tracer, &packed);
    }

    #[test]
    fn packing_twice_gives_the_same_words() {
        let (scene, registry) = scene_and_registry();
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        let (a, b) = (tracer.pack().unwrap(), tracer.pack().unwrap());
        assert_eq!(a, b);
        assert_eq!(a.checksum(), b.checksum());
    }

    #[test]
    fn lists_that_would_make_the_words_too_large_are_left_out() {
        let (scene, registry) = scene_and_registry();
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        let whole = tracer.pack().unwrap();
        assert!(!whole.section(SEC_REACH).unwrap().is_empty());
        let small = tracer.pack_limited(whole.words.len() * 4 - 4).unwrap();
        assert!(small.section(SEC_REACH).unwrap().is_empty());
        assert_eq!(small.emitters, whole.emitters);
        tracer.check_packed(&small).unwrap();
        assert_eq!(small, tracer.pack_without_lists().unwrap());
    }

    #[test]
    fn a_damaged_header_is_an_error() {
        let (scene, registry) = scene_and_registry();
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        let mut packed = tracer.pack().unwrap();
        packed.words[0] = 0;
        assert!(unpack(&packed).is_err());
    }

    #[test]
    fn the_page_size_grows_only_when_needed() {
        assert_eq!(page_shift(0), Ok(17));
        assert_eq!(page_shift(4 << 17), Ok(17));
        assert_eq!(page_shift((4 << 17) + 1), Ok(18));
        assert_eq!(page_shift(750_775), Ok(18));
        assert_eq!(page_shift((4 << 19) + 1), Ok(20));
        assert_eq!(page_shift(4 << 20), Ok(20));
        let e = page_shift((4 << 20) + 1).unwrap_err();
        assert!(
            e.contains("Make it smaller") && e.contains("4194305 stored bricks"),
            "{e}"
        );
        // The smallest page is the default binding limit.
        assert_eq!((WORDS_PER_BRICK * 4) << MIN_PAGE_SHIFT, MAX_BUFFER_BYTES);
    }

    #[test]
    fn every_page_size_holds_the_same_cells() {
        let (scene, registry) = scene_and_registry();
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        let whole = tracer.pack().unwrap();
        // Pages of one and two bricks cut the pool into several pages.
        for shift in [0, 1, 18, 19, 20] {
            let packed = tracer.pack_paged(shift).unwrap();
            assert_round_trip(&tracer, &packed);
            assert_eq!(packed.words, whole.words);
            assert_eq!(packed.pool_pages.concat(), whole.pool_pages.concat());
            assert_eq!(packed.checksum(), whole.checksum());
        }
        assert!(tracer.pack_paged(0).unwrap().pool_pages.len() > 1);
    }

    #[test]
    fn a_big_buffer_is_an_error() {
        assert!(check_size("x", MAX_BUFFER_BYTES, MAX_BUFFER_BYTES).is_ok());
        let e = check_size("the atlas", MAX_BUFFER_BYTES + 1, MAX_BUFFER_BYTES).unwrap_err();
        assert!(e.contains("the atlas") && e.contains("128 MiB"), "{e}");
    }
}
