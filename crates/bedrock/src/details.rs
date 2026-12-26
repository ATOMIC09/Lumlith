//! What single cells of a 3D scene show beyond their block state (the colour of a bed, the text
//! of a sign, a banner, the items in a frame or on a shelf, double chests, armor stands), and the
//! step that puts such parts into the scene.

mod banner;
mod book;
pub(crate) mod chest;
pub(crate) mod geometry;
mod heads;
mod held;
mod items;
mod pot;
mod shine;
mod stand;

pub use items::{ItemPicture, item_picture};
pub use stand::armor_stands;
pub(crate) use stand::{StandFiles, Stands, place as stand_place};

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};

use blocks::{Family, Material, Model, ModelFace, ModelId, Opacity, Part, Registry, Shape};
use scene::{BRICK, BRICK_CELLS, Brick, Scene, SceneError};
use world::BlockState;

use crate::entities::{BlockEntity, BlockEntityKind, SignSide};
use crate::font::{Font, TextPicture, TextStyle};
use crate::models::{SIGN_THICK, SignKind, sign_kind, sign_turn, spin};
use crate::packs::RgbaImage;

/// How far (in 1/16 block) a part may graze a cell without being put into it.
const GRAZE: f32 = 1e-3;

/// How far the text lies before the board, in 1/16 block.
const TEXT_LIFT: f32 = 0.03;

/// The light level of glowing text: it is seen in its own colour and casts next to no light.
const GLOW_LEVEL: f32 = 0.001;

/// The key of the image the block state gives every bed.
const RED_BED: &str = "textures/entity/bed/red";

/// The bed images by the dye number of a bed.
const BED_COLOURS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "silver",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

/// Parts added to one cell, or put in place of its model.
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    /// The block's x, y and z.
    pub cell: [i32; 3],
    /// Whether the cell's own model is dropped first.
    pub replace: bool,
    /// Parts in 1/16 block relative to the cell; they may reach out of it.
    pub parts: Vec<Part>,
}

/// Details and the images they use that are not in a pack.
#[derive(Debug, Default)]
pub struct Details {
    /// The details, in the order of their sources.
    pub list: Vec<Detail>,
    /// The generated images by the key their faces name; equal images are stored once.
    pub images: BTreeMap<String, RgbaImage>,
    /// What was left out: items of frames and shelves for want of a picture and plants of flower
    /// pots without a rule (by name), and what of armor stands is not drawn.
    pub missing: BTreeMap<String, usize>,
}

/// How many details a scene got.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DetailCounts {
    /// Details that are in the scene.
    pub drawn: usize,
    /// Details left out because the scene holds as many models as it can.
    pub left_out: usize,
}

impl Details {
    fn image_key(&mut self, image: RgbaImage) -> String {
        // Named after its content, so that equal pictures share a key, also between runs of
        // [`block_details`].
        let mut hasher = std::hash::DefaultHasher::new();
        (image.width, image.height, &image.pixels).hash(&mut hasher);
        let key = format!("generated/details/{:016x}", hasher.finish());
        self.images.entry(key.clone()).or_insert(image);
        key
    }
}

fn short_name(state: &BlockState) -> &str {
    short_name_of(&state.name)
}

/// The name without the namespace of the game.
fn short_name_of(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// The bed of `colour` in place of the red one of `model`; `None` for a red bed.
fn bed(cell: [i32; 3], colour: u8, model: &Model) -> Option<Detail> {
    let name = BED_COLOURS.get(usize::from(colour))?;
    if *name == "red" {
        return None;
    }
    let image = format!("textures/entity/bed/{name}");
    let mut parts = model.parts.clone();
    for part in &mut parts {
        let faces: Vec<&mut ModelFace> = match &mut part.shape {
            Shape::Box { faces, .. } | Shape::Liquid { faces, .. } => {
                faces.iter_mut().flatten().collect()
            }
            Shape::Quad { face, .. } => vec![face],
        };
        for face in faces {
            if face.image == RED_BED {
                face.image.clone_from(&image);
            }
        }
    }
    Some(Detail {
        cell,
        replace: true,
        parts,
    })
}

/// Where the text of a kind of sign lies, built with the front on the south.
struct Board {
    /// The z of the front and of the back of the board.
    front: f32,
    back: f32,
    /// The y of the board's top edge.
    top: f32,
    /// The side of a font pixel, and the top of the first line under the board's top edge.
    pixel: f32,
    margin: f32,
    /// The widest line, in font pixels.
    width: i32,
}

fn board(kind: SignKind) -> Board {
    let half = SIGN_THICK / 2.0;
    let plain = |front, back, top| Board {
        front,
        back,
        top,
        pixel: 0.175,
        margin: 0.875,
        width: 90,
    };
    match kind {
        SignKind::Standing => plain(8.0 + half, 8.0 - half, 16.0),
        SignKind::Wall => plain(SIGN_THICK, 0.0, 12.0),
        SignKind::Hanging => Board {
            front: 9.0,
            back: 7.0,
            top: 10.0,
            pixel: 0.225,
            margin: 0.85,
            width: 60,
        },
    }
}

/// The quad that shows `picture` on the south side of a board whose south face is at z `face`.
fn text_quad(at: &Board, face: f32, picture: &TextPicture, key: String, glow: bool) -> Part {
    let texel = at.pixel / 2.0;
    let x0 = 8.0 + picture.left as f32 * texel;
    let pixel = texel * picture.scale as f32;
    let x1 = x0 + picture.image.width as f32 * pixel;
    let y1 = at.top - at.margin - picture.top as f32 * texel;
    let y0 = y1 - picture.image.height as f32 * pixel;
    let z = face + TEXT_LIFT;
    let mut material = Material::plain(Opacity::Cutout);
    if glow {
        material.emission = GLOW_LEVEL;
    }
    Part::quad(
        [[x0, y1, z], [x1, y1, z], [x1, y0, z], [x0, y0, z]],
        ModelFace::new(key),
        material,
    )
}

/// The text of both sides of a sign; `None` when neither shows anything.
fn sign(
    cell: [i32; 3],
    sides: [&SignSide; 2],
    state: &BlockState,
    font: &mut Font,
    details: &mut Details,
) -> Option<Detail> {
    let (kind, _) = sign_kind(short_name(state))?;
    let turn = sign_turn(kind, state)?;
    let at = board(kind);
    let mut parts = Vec::new();
    for (side, back) in sides.into_iter().zip([false, true]) {
        let [_, r, g, b] = side.colour.to_be_bytes();
        let style = TextStyle {
            colour: [r, g, b],
            glow: side.glow,
            max_width: at.width,
        };
        let Some(picture) = font.picture(&side.lines, style) else {
            continue;
        };
        let face = if back { 16.0 - at.back } else { at.front };
        let key = details.image_key(picture.image.clone());
        let mut part = text_quad(&at, face, &picture, key, side.glow);
        if back {
            // Half a turn about the middle of the cell.
            if let Shape::Quad { corners, .. } = &mut part.shape {
                *corners = corners.map(|c| [16.0 - c[0], c[1], 16.0 - c[2]]);
            }
        }
        parts.push(part);
    }
    if parts.is_empty() {
        return None;
    }
    Some(Detail {
        cell,
        replace: false,
        parts: spin(parts, turn).parts,
    })
}

/// What the details are made with, beyond the block entities and the cells.
pub struct Sources<'a> {
    /// The font of sign texts.
    pub font: &'a mut Font,
    /// Whether the packs have an image of this key.
    pub has_image: &'a dyn Fn(&str) -> bool,
    /// The bytes of a game file by its path in a pack.
    pub read: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    /// The image of this key, one frame of an animated one.
    pub image: &'a dyn Fn(&str) -> Option<RgbaImage>,
    /// The image name of the picture of a map, by its id.
    pub map: &'a dyn Fn(i64) -> Option<String>,
    /// The model of a block state on its own.
    pub block_model: &'a dyn Fn(&BlockState) -> (Family, Model),
}

/// The details of `entities`. `cell` gives the block states and the model of the scene's cell
/// at a position, `None` for air and positions outside the scene. Stops early when `stop`
/// says so.
pub fn block_details<'a>(
    entities: &[BlockEntity],
    cell: impl Fn([i32; 3]) -> Option<(&'a [BlockState], &'a Model)>,
    sources: &mut Sources<'_>,
    stop: impl Fn() -> bool,
) -> Details {
    let mut details = Details::default();
    let mut images = items::Images::default();
    for entity in entities {
        if stop() {
            return details;
        }
        let pos = entity.pos;
        let Some((states, model)) = cell(pos) else {
            continue;
        };
        let detail = match &entity.kind {
            BlockEntityKind::Bed { colour } => states
                .iter()
                .any(|s| short_name(s) == "bed")
                .then(|| bed(pos, *colour, model))
                .flatten(),
            BlockEntityKind::Sign { front, back, .. } => states
                .iter()
                .find(|s| sign_kind(short_name(s)).is_some())
                .and_then(|s| sign(pos, [front, back], s, sources.font, &mut details)),
            BlockEntityKind::Banner {
                base,
                ominous,
                patterns,
            } => states
                .iter()
                .any(|s| short_name(s).ends_with("_banner"))
                .then(|| {
                    let cloth = (*base, *ominous, patterns.as_slice());
                    banner::banner(pos, cloth, model, sources, &mut details)
                })
                .flatten(),
            BlockEntityKind::Frame {
                glow,
                item: Some(item),
                rotation,
            } => items::frame(
                pos,
                (*glow, item, *rotation),
                states,
                sources,
                &mut images,
                &mut details,
            ),
            BlockEntityKind::FlowerPot { plant: Some(plant) }
                if states.iter().any(|s| short_name(s) == "flower_pot") =>
            {
                let detail = pot::plant(pos, plant, sources);
                if detail.is_none() {
                    *details.missing.entry(plant.name.clone()).or_default() += 1;
                }
                detail
            }
            BlockEntityKind::DecoratedPot { sherds, .. } => states
                .iter()
                .find(|s| short_name(s) == "decorated_pot")
                .map(|s| pot::decorated(pos, sherds, s, model, sources)),
            BlockEntityKind::Shelf { items } => {
                items::shelf(pos, items, states, sources, &mut images, &mut details)
            }
            BlockEntityKind::Skull {
                skull_type,
                rotation,
            } => heads::head(pos, (*skull_type, *rotation), states, model, sources),
            BlockEntityKind::Lectern { book: true } => states
                .iter()
                .find(|s| short_name(s) == "lectern")
                .and_then(|s| book::lectern(pos, s, sources)),
            BlockEntityKind::EnchantTable { turn } => states
                .iter()
                .any(|s| short_name(s) == "enchanting_table")
                .then(|| book::table(pos, *turn, sources))
                .flatten(),
            BlockEntityKind::Other(other) => other
                .facing
                .and_then(|facing| heads::shulker(pos, facing, states, model)),
            _ => None,
        };
        details.list.extend(detail);
    }
    // Both halves of a pair, also the one that records nothing.
    for (pos, other) in chest::pairs(entities) {
        if stop() {
            break;
        }
        details.list.extend(chest::half(pos, other, &cell));
    }
    details
}

/// The cells, counted from the part's own, that a part reaches on one axis from `lo` to `hi`.
fn reach(lo: f32, hi: f32) -> std::ops::RangeInclusive<i32> {
    let first = ((lo + GRAZE) / 16.0).floor() as i32;
    let last = ((hi - GRAZE) / 16.0).floor() as i32;
    if last >= first {
        first..=last
    } else if first <= 0 {
        // A flat part on a cell border goes into one of the two cells, the own one if it can.
        first..=first
    } else {
        last..=last
    }
}

/// The part in each cell it reaches, as cell offset and the part in that cell's coordinates.
pub(crate) fn spread(part: &Part) -> Vec<([i32; 3], Part)> {
    let points: Vec<[f32; 3]> = match &part.shape {
        Shape::Box { min, max, .. } => vec![*min, *max],
        Shape::Quad { corners, .. } => corners.to_vec(),
        Shape::Liquid { .. } => return vec![([0; 3], part.clone())],
    };
    let range: [_; 3] = std::array::from_fn(|a| {
        let lo = points.iter().fold(f32::MAX, |m, p| m.min(p[a]));
        let hi = points.iter().fold(f32::MIN, |m, p| m.max(p[a]));
        reach(lo, hi)
    });
    let mut out = Vec::new();
    for y in range[1].clone() {
        for z in range[2].clone() {
            for x in range[0].clone() {
                let by = [x, y, z].map(|k| (k * 16) as f32);
                let shift = |p: [f32; 3]| std::array::from_fn(|a| p[a] - by[a]);
                let mut moved = part.clone();
                match &mut moved.shape {
                    Shape::Box { min, max, .. } => {
                        *min = shift(*min);
                        *max = shift(*max);
                    }
                    Shape::Quad { corners, .. } => *corners = corners.map(shift),
                    Shape::Liquid { .. } => {}
                }
                out.push(([x, y, z], moved));
            }
        }
    }
    out
}

/// What one cell gets.
#[derive(Default)]
struct Change {
    replace: bool,
    parts: Vec<Part>,
    /// The details that have parts here.
    from: Vec<usize>,
}

/// Puts `details` into the scene: every cell they touch gets a model of its own parts (unless
/// replaced) and the added ones, added to `registry`. Equal models are shared. Details that need
/// more models than a scene holds are left out and counted.
pub fn apply(
    scene: Scene,
    registry: &mut Registry,
    details: &[Detail],
) -> Result<(Scene, DetailCounts), SceneError> {
    apply_where(scene, registry, details, |_| true)
}

/// Like [`apply`], leaving as they are the cells whose model `takes` refuses.
pub fn apply_where(
    scene: Scene,
    registry: &mut Registry,
    details: &[Detail],
    takes: impl Fn(&Model) -> bool,
) -> Result<(Scene, DetailCounts), SceneError> {
    // By y, z, x, so that the models get the same ids every time.
    let mut cells: BTreeMap<[i32; 3], Change> = BTreeMap::new();
    let bbox = *scene.bbox();
    for (index, detail) in details.iter().enumerate() {
        for part in &detail.parts {
            for (offset, moved) in spread(part) {
                let [x, y, z]: [i32; 3] = std::array::from_fn(|a| detail.cell[a] + offset[a]);
                if !bbox.contains(x, y, z) {
                    continue;
                }
                let change = cells.entry([y, z, x]).or_default();
                change.parts.push(moved);
                change.from.push(index);
            }
        }
        let [x, y, z] = detail.cell;
        if detail.replace && bbox.contains(x, y, z) {
            cells.entry([y, z, x]).or_default().replace = true;
        }
    }

    let room = usize::from(u16::MAX) - scene.models().len();
    let mut added: Vec<ModelId> = Vec::new();
    let mut shared: HashMap<String, u16> = HashMap::new();
    let mut changes: HashMap<[i32; 3], u16> = HashMap::new();
    let mut left_out: BTreeSet<usize> = BTreeSet::new();
    let mut drawn: BTreeSet<usize> = BTreeSet::new();
    for ([y, z, x], change) in cells {
        let old = scene.model_id(scene.cell(x, y, z));
        if old.is_some_and(|id| !takes(registry.get(id))) {
            continue;
        }
        let (family, states, mut model) = match old {
            Some(id) => (
                registry.family(id),
                registry.states(id).to_vec(),
                registry.get(id).clone(),
            ),
            None => (Family::Special, Vec::new(), Model::air()),
        };
        if change.replace {
            model.parts.clear();
        }
        model.parts.extend(change.parts);
        let key = format!("{model:?}");
        let id = match shared.get(&key) {
            Some(&id) => id,
            None if added.len() < room => {
                added.push(registry.add(family, model, states));
                let id = (scene.models().len() + added.len()) as u16;
                shared.insert(key, id);
                id
            }
            None => {
                left_out.extend(change.from);
                continue;
            }
        };
        drawn.extend(change.from);
        changes.insert([x, y, z], id);
    }
    let counts = DetailCounts {
        drawn: drawn.difference(&left_out).count(),
        left_out: left_out.len(),
    };
    if changes.is_empty() {
        return Ok((scene, counts));
    }
    Ok((with_cells(&scene, &added, &changes)?, counts))
}

/// The scene with `added` models after its own and the scene ids of `changes` put in place.
fn with_cells(
    scene: &Scene,
    added: &[ModelId],
    changes: &HashMap<[i32; 3], u16>,
) -> Result<Scene, SceneError> {
    let min = scene.bbox().min;
    let mut bricks: HashMap<[usize; 3], Vec<(usize, u16)>> = HashMap::new();
    for (cell, &id) in changes {
        let p: [usize; 3] = std::array::from_fn(|a| (cell[a] - min[a]) as usize);
        let at = ((p[1] % BRICK) << 6) | ((p[2] % BRICK) << 3) | (p[0] % BRICK);
        bricks
            .entry(p.map(|v| v / BRICK))
            .or_default()
            .push((at, id));
    }
    scene.with_cells(added, |bx, by, bz, ids| {
        match scene.brick(bx, by, bz) {
            Brick::Empty => *ids = [0; BRICK_CELLS],
            Brick::Uniform(id) => *ids = [id; BRICK_CELLS],
            Brick::Stored(stored) => ids.copy_from_slice(stored),
        }
        for &(at, id) in bricks.get(&[bx, by, bz]).into_iter().flatten() {
            ids[at] = id;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::tests::made_up;
    use blocks::Face;
    use world::PropValue;

    pub(super) fn no_blocks(_: &BlockState) -> (Family, Model) {
        (Family::Unknown, Model::fallback())
    }

    pub(super) fn sources_with<'a>(
        font: &'a mut Font,
        image: &'a dyn Fn(&str) -> Option<RgbaImage>,
        block_model: &'a dyn Fn(&BlockState) -> (Family, Model),
    ) -> Sources<'a> {
        Sources {
            font,
            has_image: &|_| true,
            read: &|_| None,
            image,
            map: &|_| None,
            block_model,
        }
    }
    use scene::RenderBox;
    use world::Dimension;

    fn quad(corners: [[f32; 3]; 4]) -> Part {
        Part::quad(
            corners,
            ModelFace::new("q"),
            Material::plain(Opacity::Cutout),
        )
    }

    /// An upright quad from (x0, y0) to (x1, y1) at z 8.
    fn upright(x0: f32, y0: f32, x1: f32, y1: f32) -> Part {
        quad([[x0, y1, 8.0], [x1, y1, 8.0], [x1, y0, 8.0], [x0, y0, 8.0]])
    }

    fn offsets(part: &Part) -> Vec<[i32; 3]> {
        spread(part).into_iter().map(|(o, _)| o).collect()
    }

    #[test]
    fn a_quad_goes_into_every_cell_it_touches() {
        assert_eq!(offsets(&upright(0.0, 0.0, 16.0, 16.0)), [[0, 0, 0]]);
        let two = upright(4.0, 0.0, 20.0, 16.0);
        assert_eq!(offsets(&two), [[0, 0, 0], [1, 0, 0]]);
        let (_, moved) = &spread(&two)[1];
        let Shape::Quad { corners, .. } = &moved.shape else {
            panic!("a quad");
        };
        assert_eq!(corners[0], [-12.0, 16.0, 8.0]);
        assert_eq!(
            offsets(&upright(-4.0, 10.0, 4.0, 20.0)),
            [[-1, 0, 0], [0, 0, 0], [-1, 1, 0], [0, 1, 0]]
        );
        // Flat on a border: one cell only.
        let flat = |y: f32| {
            quad([
                [0.0, y, 0.0],
                [16.0, y, 0.0],
                [16.0, y, 16.0],
                [0.0, y, 16.0],
            ])
        };
        assert_eq!(offsets(&flat(0.0)), [[0, 0, 0]]);
        assert_eq!(offsets(&flat(16.0)), [[0, 0, 0]]);
    }

    fn state(name: &str, properties: Vec<(String, PropValue)>) -> BlockState {
        BlockState::new(format!("minecraft:{name}"), properties)
    }

    fn cube(registry: &mut Registry, name: &str) -> ModelId {
        registry.model(&state(name, vec![]), |_| {
            (
                Family::Cube,
                Model::cube(
                    Face::ALL.map(|_| ModelFace::new(name.to_string())),
                    Material::plain(Opacity::Opaque),
                ),
            )
        })
    }

    fn detail(cell: [i32; 3], replace: bool, parts: Vec<Part>) -> Detail {
        Detail {
            cell,
            replace,
            parts,
        }
    }

    #[test]
    fn cells_of_a_uniform_brick_are_replaced_and_equal_models_shared() {
        let mut registry = Registry::new();
        let stone = cube(&mut registry, "stone");
        let bbox = RenderBox::new(Dimension::Overworld, [0; 3], [16, 8, 8]).unwrap();
        let scene = Scene::from_cells(bbox, vec![stone], |x, _, _| u16::from(x < 8)).unwrap();
        let part = upright(0.0, 0.0, 16.0, 16.0);
        let list = [
            detail([1, 2, 3], true, vec![part.clone()]),
            detail([2, 2, 3], true, vec![part.clone()]),
            detail([3, 2, 3], false, vec![part.clone()]),
            // Reaches into the empty brick next door.
            detail([7, 0, 0], false, vec![upright(8.0, 0.0, 24.0, 16.0)]),
            // Outside the box.
            detail([20, 0, 0], false, vec![part.clone()]),
        ];
        let (scene, counts) = apply(scene, &mut registry, &list).unwrap();
        assert_eq!(
            counts,
            DetailCounts {
                drawn: 4,
                left_out: 0
            }
        );
        assert!(matches!(scene.brick(0, 0, 0), Brick::Stored(_)));
        let model = |x, y, z| registry.get(scene.model_id(scene.cell(x, y, z)).unwrap());
        assert_eq!(model(1, 2, 3).parts, std::slice::from_ref(&part));
        assert_eq!(scene.cell(1, 2, 3), scene.cell(2, 2, 3));
        assert_eq!(model(3, 2, 3).parts.len(), 2);
        assert_eq!(model(4, 2, 3).parts.len(), 1);
        assert_eq!(model(7, 0, 0).parts.len(), 2);
        assert_eq!(model(8, 0, 0).parts.len(), 1);
        assert_eq!(scene.cell(9, 0, 0), 0);
    }

    #[test]
    fn details_beyond_the_model_limit_are_left_out() {
        let mut registry = Registry::new();
        let stone = cube(&mut registry, "stone");
        let bbox = RenderBox::new(Dimension::Overworld, [0; 3], [8; 3]).unwrap();
        let models = vec![stone; usize::from(u16::MAX) - 1];
        let scene = Scene::from_cells(bbox, models, |_, _, _| 0).unwrap();
        let list = [
            detail([0, 0, 0], false, vec![upright(0.0, 0.0, 16.0, 16.0)]),
            detail([1, 0, 0], false, vec![upright(0.0, 0.0, 8.0, 16.0)]),
        ];
        let (scene, counts) = apply(scene, &mut registry, &list).unwrap();
        assert_eq!(
            counts,
            DetailCounts {
                drawn: 1,
                left_out: 1
            }
        );
        assert_eq!(scene.cell(0, 0, 0), u16::MAX);
        assert_eq!(scene.cell(1, 0, 0), 0);
    }

    #[test]
    fn a_bed_gets_the_image_of_its_colour() {
        let model = Model::cube(
            Face::ALL.map(|_| ModelFace::new(RED_BED)),
            Material::plain(Opacity::Cutout),
        );
        let blue = bed([0; 3], 11, &model).unwrap();
        assert!(blue.replace);
        assert!(
            blue.parts[0]
                .model_faces()
                .all(|f| f.image == "textures/entity/bed/blue")
        );
        assert_eq!(bed([0; 3], 14, &model), None);
        assert_eq!(bed([0; 3], 16, &model), None);
    }

    #[test]
    fn signs_get_text_on_both_sides_and_equal_pictures_are_shared() {
        let side = |text: &str, glow| SignSide {
            lines: vec![text.to_string()],
            colour: 0xFF00_0000,
            glow,
        };
        let sign_at = |x, front: SignSide, back: SignSide| BlockEntity {
            pos: [x, 0, 0],
            kind: BlockEntityKind::Sign {
                hanging: false,
                front,
                back,
                waxed: false,
            },
        };
        let entities = [
            sign_at(0, side("Gate", false), side("Gate", false)),
            sign_at(1, side("Gate", true), side("", false)),
            sign_at(2, side("", false), side("", false)),
        ];
        let states = [state(
            "standing_sign",
            vec![("ground_sign_direction".to_string(), PropValue::Int(0))],
        )];
        let model = Model::air();
        let details = block_details(
            &entities,
            |_| Some((&states[..], &model)),
            &mut sources_with(&mut made_up(), &|_| None, &no_blocks),
            || false,
        );
        assert_eq!(details.list.len(), 2);
        // The plain and the glowing picture.
        assert_eq!(details.images.len(), 2);
        let both = &details.list[0].parts;
        let corners = |p: &Part| match &p.shape {
            Shape::Quad { corners, .. } => *corners,
            _ => panic!("a quad"),
        };
        let front = corners(&both[0]);
        let back = corners(&both[1]);
        assert!((front[0][2] - (8.0 + SIGN_THICK / 2.0 + TEXT_LIFT)).abs() < 1e-4);
        assert!((back[0][2] - (8.0 - SIGN_THICK / 2.0 - TEXT_LIFT)).abs() < 1e-4);
        // Both read from left to right: the front towards +x, the back towards -x.
        assert!(front[1][0] > front[0][0] && back[1][0] < back[0][0]);
        // The first line starts 0.875 under the board's top.
        assert!((front[0][1] - (16.0 - 0.875)).abs() < 1e-4);
        assert_eq!(both[0].material.emission, 0.0);
        assert_eq!(details.list[1].parts[0].material.emission, GLOW_LEVEL);
    }
}
