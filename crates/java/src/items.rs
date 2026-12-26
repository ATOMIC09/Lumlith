//! The look of an item: its faces and how it is placed in a frame or a hand.
//!
//! A flat item is a sheet with one picture made of its layers. The key of that picture says all
//! there is to it: `lumlith:item/`, then per layer its picture and, after `:`, the colour that
//! multiplies it, the layers separated by `;`.

use std::cell::{Cell, RefCell};

use blocks::image::RgbaImage;
use blocks::surface::TintColours;
use blocks::{Face, Tint};
use serde_json::{Value, json};
use world::{BlockState, PropValue};

use crate::carried::short;
use crate::faces::{box_corners, place};
use crate::models::{BlockModel, resolve};
use crate::quad::{Affine, Quad, of_part, quad, rect};
use crate::shine;
use crate::special::{banner, held};
use crate::things::Item;
use crate::{GameFiles, special, tint_kinds};

/// The start of the keys of made item pictures.
pub(crate) const PREFIX: &str = "lumlith:item/";
/// The colour of leather that was not dyed.
pub(crate) const LEATHER: u32 = 0xA0_6540;

/// How a model file places an item somewhere.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Display {
    /// Degrees about x, y and z; the point is turned about z first.
    pub(crate) rotation: [f32; 3],
    /// In 1/16 block.
    pub(crate) translation: [f32; 3],
    pub(crate) scale: [f32; 3],
}

impl Default for Display {
    fn default() -> Display {
        Display {
            rotation: [0.0; 3],
            translation: [0.0; 3],
            scale: [1.0; 3],
        }
    }
}

impl Display {
    fn of(value: &Value) -> Display {
        let three = |key: &str, or: f32| {
            std::array::from_fn(|k| {
                let v = value.get(key).and_then(|l| l.get(k));
                v.and_then(Value::as_f64).map_or(or, |v| v as f32)
            })
        };
        Display {
            rotation: three("rotation", 0.0),
            translation: three("translation", 0.0),
            scale: three("scale", 1.0),
        }
    }

    /// The turn alone.
    pub(crate) fn turn(&self) -> Affine {
        let [x, y, z] = self.rotation;
        Affine::turn(2, z)
            .then(Affine::turn(1, y))
            .then(Affine::turn(0, x))
    }

    /// The faces of an item (0 to 16) placed, the middle of the item at the origin before.
    pub(crate) fn place(&self, quads: &[Quad]) -> Vec<Quad> {
        let map = self.turn().then(Affine::shift(self.translation));
        quads
            .iter()
            .map(|q| {
                let mut q = q.clone();
                q.corners = q
                    .corners
                    .map(|p| map.apply(std::array::from_fn(|k| (p[k] - 8.0) * self.scale[k])));
                q
            })
            .collect()
    }
}

/// An item as it is seen.
pub(crate) struct Look {
    /// The faces in the item's own space, 0 to 16.
    pub(crate) quads: Vec<Quad>,
    /// Where an item frame or a shelf puts it.
    pub(crate) fixed: Display,
    /// Where the right hand holds it.
    pub(crate) hand: Display,
    /// Where the model says the left hand holds it; without it the right place is taken. The
    /// stand mirrors whichever it is.
    pub(crate) left: Option<Display>,
    /// Where a shelf puts it, when that is not as in a frame.
    pub(crate) shelf: Option<Display>,
}

/// Where an item's look is asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum At {
    Hand,
    Frame,
    Shelf,
}

impl At {
    /// The name item files have for the place; none of those a hand has is ever named.
    fn context(self) -> Option<&'static str> {
        match self {
            At::Hand => None,
            At::Frame => Some("fixed"),
            At::Shelf => Some("on_shelf"),
        }
    }
}

/// One model an item file names.
struct Named {
    model: String,
    tints: Vec<Value>,
    /// The model gives only the placing; the shape is that of the block.
    special: bool,
}

/// The model of the case of a choice by place that names `context`.
fn case_of<'a>(value: &'a Value, context: &str) -> Option<&'a Value> {
    if short(value.get("property")?.as_str()?) != "display_context" {
        return None;
    }
    let cases = value.get("cases")?.as_array()?;
    let names = |when: &Value| match when.as_array() {
        Some(list) => list.iter().any(|w| w == context),
        None => when == context,
    };
    let case = cases.iter().find(|c| c.get("when").is_some_and(names))?;
    case.get("model")
}

/// The models of the part of an item file that shows when nothing special is going on.
fn walk(value: &Value, depth: u32, context: Option<&str>, out: &mut Vec<Named>) {
    let kind = value.get("type").and_then(Value::as_str).map(short);
    if depth > 32 {
        return;
    }
    let mut next = |v: Option<&Value>| {
        if let Some(v) = v {
            walk(v, depth + 1, context, out);
        }
    };
    let text = |key| value.get(key).and_then(Value::as_str).map(str::to_owned);
    match kind {
        Some("model") => {
            if let Some(model) = text("model") {
                let tints = value.get("tints").and_then(Value::as_array);
                out.push(Named {
                    model,
                    tints: tints.cloned().unwrap_or_default(),
                    special: false,
                });
            }
        }
        Some("special") => {
            if let Some(model) = text("base") {
                out.push(Named {
                    model,
                    tints: Vec::new(),
                    special: true,
                });
            }
        }
        Some("composite") => {
            for model in value
                .get("models")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                next(Some(model));
            }
        }
        Some("condition") => next(value.get("on_false")),
        Some("select") => next(context.and_then(|c| case_of(value, c)).or_else(|| {
            value
                .get("fallback")
                .or_else(|| value.get("cases")?.get(0)?.get("model"))
        })),
        Some("range_dispatch") => next(
            value
                .get("fallback")
                .or_else(|| value.get("entries")?.get(0)?.get("model")),
        ),
        _ => {}
    }
}

/// A model file with what its parents give it.
struct Chain {
    model: BlockModel,
    /// It comes from the model that draws pictures as sheets.
    flat: bool,
    fixed: Display,
    hand: Display,
    left: Option<Display>,
    shelf: Option<Display>,
}

fn chain(files: &GameFiles, name: &str) -> Option<Chain> {
    let flat = Cell::new(false);
    let read = RefCell::new(Vec::new());
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let model = resolve(name, |name| {
        // The built-in parents have no file.
        if name.starts_with("builtin/") {
            flat.set(flat.get() || name == "builtin/generated");
            return Some(json!({}));
        }
        flat.set(flat.get() || name == "item/generated");
        let value = files
            .json(&format!("assets/minecraft/models/{name}.json"))
            .ok()?;
        read.borrow_mut().push(value.clone());
        Some(value)
    })?;
    let read = read.into_inner();
    // The nearest model that says it.
    let said = |key: &str| {
        read.iter()
            .find_map(|v| v.get("display")?.get(key))
            .map(Display::of)
    };
    let display = |key: &str| said(key).unwrap_or_default();
    Some(Chain {
        model,
        flat: flat.get(),
        fixed: display("fixed"),
        hand: display("thirdperson_righthand"),
        left: said("thirdperson_lefthand"),
        shelf: said("on_shelf"),
    })
}

/// A colour as item files write it: one number, or three from 0 to 1.
fn colour_of(value: &Value) -> Option<u32> {
    if let Some(n) = value.as_i64() {
        return Some(n as u32 & 0xFF_FFFF);
    }
    let channel = |k: usize| Some((value.get(k)?.as_f64()?.clamp(0.0, 1.0) * 255.0) as u32);
    Some(channel(0)? << 16 | channel(1)? << 8 | channel(2)?)
}

fn packed([r, g, b]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

/// The colour one entry of `tints` gives, `own` being the item's dye.
fn tint_of(tint: &Value, own: Option<u32>) -> Option<u32> {
    let stored = || {
        tint.get("value")
            .or_else(|| tint.get("default"))
            .and_then(colour_of)
    };
    match tint.get("type").and_then(Value::as_str).map(short) {
        Some("dye") => own.or_else(stored),
        Some("grass") => Some(packed(TintColours::default().colour(Tint::Grass))),
        _ => stored(),
    }
}

/// The block of an item's name, standing so that its front looks south.
pub(crate) fn block_of(id: &str) -> BlockState {
    // At no turn a head looks north, a banner south.
    let rotation = if id.ends_with("_head") || id.ends_with("_skull") {
        "8"
    } else {
        "0"
    };
    let properties = [("facing", "south"), ("rotation", rotation)]
        .map(|(k, v)| (k.to_owned(), PropValue::Str(v.to_owned())));
    BlockState::new(format!("minecraft:{id}"), properties.to_vec())
}

/// The sheet of the layers: the front towards +z and the back showing the same texel at each
/// point, one unit apart.
fn sheet(files: &GameFiles, chain: &Chain, id: &str, named: &Named, own: Option<u32>) -> Vec<Quad> {
    let mut spec = Vec::new();
    for (i, layer) in ["layer0", "layer1", "layer2", "layer3", "layer4"]
        .into_iter()
        .enumerate()
    {
        let Some((path, _)) = chain.model.texture(layer) else {
            continue;
        };
        if path == layer || !files.has_texture(path) || path.contains([';', ':', '+']) {
            continue;
        }
        let mut colour = named.tints.get(i).and_then(|t| tint_of(t, own));
        // Before item files the game's program held these colours.
        if named.tints.is_empty() && i == 0 {
            if id.starts_with("leather_") {
                colour = Some(own.unwrap_or(LEATHER));
            } else if path.starts_with("block/") {
                let tint = tint_kinds::kind(&block_of(id), 0);
                if tint != Tint::None {
                    colour = Some(packed(TintColours::default().colour(tint)));
                }
            }
        }
        spec.push(match colour {
            Some(c) => format!("{path}:{c:06x}"),
            None => path.to_owned(),
        });
    }
    if spec.is_empty() {
        return Vec::new();
    }
    let key = format!("{PREFIX}{}", spec.join(";"));
    let side = |face, z: f32, uvs| {
        let corners = box_corners(face, [0.0, 0.0, z], [16.0, 16.0, z]);
        quad(files, &key, corners, uvs)
    };
    let [a, b, c, d] = rect([0.0, 0.0, 16.0, 16.0]);
    vec![
        side(Face::South, 8.5, [a, b, c, d]),
        side(Face::North, 7.5, [b, a, d, c]),
    ]
}

/// The boxes of a model as blocks are built, with the tint kinds of the block of this name.
fn boxes(files: &GameFiles, model: &BlockModel, id: &str) -> Option<Vec<Quad>> {
    let state = block_of(id);
    let mut out = Vec::new();
    for element in &model.elements {
        for (source, placed) in place(element, [0; 3], false) {
            let (image, _) = model.texture(&source.texture)?;
            if !files.has_texture(image) {
                return None;
            }
            let mut q = quad(files, image, placed.corners, placed.uvs);
            if let Some(index) = source.tintindex {
                q.face.tint = tint_kinds::kind(&state, index);
            }
            out.push(q);
        }
    }
    Some(out)
}

/// The shape of the block of the item's name, when the game's program holds it.
fn block_shape(files: &GameFiles, id: &str) -> Vec<Quad> {
    special::model(files, &block_of(id))
        .map(|(_, model)| model.parts.iter().flat_map(of_part).collect())
        .unwrap_or_default()
}

/// The shape of an item the game's program draws by itself; `None` for any other item and for
/// a model that has a shape of its own.
fn held_shape(files: &GameFiles, item: &Item, chain: &Chain) -> Option<Vec<Quad>> {
    if chain.flat || !chain.model.elements.is_empty() {
        return None;
    }
    match item.id.as_str() {
        "shield" => Some(held::shield(files, &shield_picture(files, item))),
        "trident" => Some(held::trident(files)),
        _ => None,
    }
}

/// The key of the picture of a shield.
fn shield_picture(files: &GameFiles, item: &Item) -> String {
    let has = |key: &str| files.has_texture(key);
    if item.base.is_none() && item.patterns.is_empty() {
        let newer = "entity/shield/shield_base_nopattern";
        let key = if has(newer) {
            newer
        } else {
            "entity/shield_base_nopattern"
        };
        return key.to_owned();
    }
    let colour = item.base.as_deref().unwrap_or("white");
    banner::key_on(&banner::SHIELD, colour, &item.patterns, &has)
}

/// The look of an item where it is asked for; `None` when there is none to show.
pub(crate) fn look(files: &GameFiles, item: &Item, at: At) -> Option<Look> {
    let id = item.id.as_str();
    let mut named = Vec::new();
    // The files may go by an older name; tints and shapes still go by the newest.
    let known = files.known_as(
        id,
        &["assets/minecraft/items/", "assets/minecraft/models/item/"],
    );
    match files.json(&format!("assets/minecraft/items/{known}.json")) {
        Ok(file) => {
            walk(file.get("model")?, 0, at.context(), &mut named);
        }
        Err(_) => named.push(Named {
            // Before item files the game's program chose the model of a trident in a hand.
            model: if id == "trident" && at == At::Hand {
                "item/trident_in_hand".to_owned()
            } else {
                format!("item/{known}")
            },
            tints: Vec::new(),
            special: false,
        }),
    }
    let mut look: Option<Look> = None;
    for named in &named {
        let Some(chain) = chain(files, &named.model) else {
            continue;
        };
        let shape = held_shape(files, item, &chain);
        let own = shape.is_some();
        let quads = if let Some(shape) = shape {
            shape
        } else if named.special {
            block_shape(files, id)
        } else if !chain.model.elements.is_empty() {
            boxes(files, &chain.model, id).unwrap_or_default()
        } else if chain.flat {
            sheet(files, &chain, id, named, item.colour)
        } else {
            block_shape(files, id)
        };
        if quads.is_empty() {
            continue;
        }
        let mut quads = quads;
        // Flat items and the shapes held shine; blocks and heads do not.
        let sheet = !named.special && chain.model.elements.is_empty() && chain.flat;
        if item.enchanted && (own || sheet) {
            let units = match (own, id) {
                (false, _) => 16,
                (true, "trident") => 32,
                (true, _) => 64,
            };
            for q in &mut quads {
                q.face.image = shine::key(files, shine::Of::Item(units), &q.face.image);
            }
        }
        match &mut look {
            Some(look) => look.quads.extend(quads),
            None => {
                look = Some(Look {
                    quads,
                    fixed: chain.fixed,
                    hand: chain.hand,
                    left: chain.left,
                    shelf: chain.shelf.filter(|_| own),
                });
            }
        }
    }
    look
}

/// A layer of a key: the picture and the colour over it.
fn layers(spec: &str) -> impl Iterator<Item = (&str, Option<u32>)> {
    spec.split(';').map(|layer| match layer.split_once(':') {
        Some((path, colour)) => (path, u32::from_str_radix(colour, 16).ok()),
        None => (layer, None),
    })
}

/// True when every picture the key after [`PREFIX`] is made of is there.
pub(crate) fn has_parts(files: &GameFiles, spec: &str) -> bool {
    layers(spec).all(|(path, _)| files.has_texture(path))
}

/// `image` at another size, each pixel taken from the nearest one.
pub(crate) fn resized(image: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    let pixels = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let at = (y * image.height / height * image.width + x * image.width / width) as usize;
            image.pixels[at * 4..at * 4 + 4].iter().copied()
        })
        .collect();
    RgbaImage {
        width,
        height,
        pixels,
    }
}

/// Multiplies by the colour and lays `over` on `under`.
fn lay(under: &mut RgbaImage, over: &RgbaImage, colour: Option<u32>) {
    let [_, r, g, b] = colour.unwrap_or(0xFF_FFFF).to_be_bytes();
    let tint = [r, g, b];
    let pixels = under.pixels.as_chunks_mut::<4>().0;
    for (p, o) in pixels.iter_mut().zip(over.pixels.as_chunks::<4>().0) {
        let a = u32::from(o[3]);
        if a == 0 {
            continue;
        }
        let below = u32::from(p[3]) * (255 - a) / 255;
        for k in 0..3 {
            let new = u32::from(o[k]) * u32::from(tint[k]) / 255;
            p[k] = ((new * a + u32::from(p[k]) * below) / (a + below)) as u8;
        }
        p[3] = (a + below) as u8;
    }
}

/// The picture of the key after [`PREFIX`].
pub(crate) fn picture(files: &GameFiles, spec: &str) -> Result<RgbaImage, String> {
    let mut found = Vec::new();
    for (path, colour) in layers(spec) {
        found.push((files.texture(path)?, colour));
    }
    let width = found.iter().map(|f| f.0.width).max().unwrap_or(1);
    let height = found.iter().map(|f| f.0.height).max().unwrap_or(1);
    let mut picture = RgbaImage {
        width,
        height,
        pixels: vec![0; width as usize * height as usize * 4],
    };
    for (image, colour) in &found {
        lay(&mut picture, &resized(image, width, height), *colour);
    }
    Ok(picture)
}

#[cfg(test)]
#[path = "items_tests.rs"]
pub(crate) mod tests;
