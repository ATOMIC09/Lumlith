//! The block model files, with their chain of parents resolved.

use std::collections::HashMap;
use std::sync::Arc;

use blocks::Face;
use serde_json::Value;

use crate::GameFiles;

/// The most models of a chain of parents, and the most `#` steps of a texture name.
const MAX_CHAIN: usize = 32;

/// The turn of an element about a point.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Turn {
    pub(crate) origin: [f32; 3],
    /// Degrees about x, y and z, turned in this order.
    pub(crate) angles: [f32; 3],
    pub(crate) rescale: bool,
}

/// One face of an element.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ElementFace {
    pub(crate) side: Face,
    pub(crate) texture: String,
    pub(crate) uv: Option<[f32; 4]>,
    pub(crate) rotation: u16,
    pub(crate) cull: Option<Face>,
    pub(crate) tintindex: Option<i32>,
}

/// One box of a model.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Element {
    pub(crate) from: [f32; 3],
    pub(crate) to: [f32; 3],
    pub(crate) faces: Vec<ElementFace>,
    pub(crate) turn: Option<Turn>,
    pub(crate) light: u8,
}

/// A texture entry: a picture key or `#other`, and whether it forces translucency.
type Texture = (String, bool);

/// A model with what its parents give it.
#[derive(Debug, Default)]
pub(crate) struct BlockModel {
    textures: HashMap<String, Texture>,
    pub(crate) elements: Vec<Element>,
}

impl BlockModel {
    /// The picture key (without the game's namespace) that a face's texture name stands for, and
    /// whether it forces translucency; `None` when the name leads nowhere.
    pub(crate) fn texture<'a>(&'a self, name: &'a str) -> Option<(&'a str, bool)> {
        let mut translucent = false;
        // A name without `#` is an entry too when there is one, else a picture key.
        let mut value = match name.strip_prefix('#') {
            Some(_) => name,
            None => match self.textures.get(name) {
                Some((value, forced)) => {
                    translucent = *forced;
                    value
                }
                None => name,
            },
        };
        for _ in 0..MAX_CHAIN {
            let Some(next) = value.strip_prefix('#') else {
                let key = value.strip_prefix("minecraft:").unwrap_or(value);
                return Some((key, translucent));
            };
            let (next, forced) = self.textures.get(next)?;
            translucent |= forced;
            value = next;
        }
        None
    }
}

/// The model of a name such as `minecraft:block/stone`; `None` when it or a parent is missing or
/// damaged.
pub(crate) fn model(files: &GameFiles, name: &str) -> Option<Arc<BlockModel>> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    files.parsed.models.get(name, || {
        resolve(name, |name| {
            files
                .json(&format!("assets/minecraft/models/{name}.json"))
                .ok()
        })
        .map(Arc::new)
    })
}

/// Follows the parents of `name`; `read` gives the JSON of a model name.
pub(crate) fn resolve(name: &str, read: impl Fn(&str) -> Option<Value>) -> Option<BlockModel> {
    let mut textures = HashMap::new();
    let mut elements = None;
    let mut next = Some(name.to_string());
    for _ in 0..MAX_CHAIN {
        let Some(name) = next.take() else {
            break;
        };
        let json = read(name.strip_prefix("minecraft:").unwrap_or(&name))?;
        if let Some(entries) = json.get("textures") {
            for (key, value) in entries.as_object()? {
                // The child is read first, so its entry stays.
                textures.entry(key.clone()).or_insert(texture(value)?);
            }
        }
        if elements.is_none()
            && let Some(list) = json.get("elements")
        {
            let list = list.as_array()?;
            elements = Some(list.iter().map(element).collect::<Option<Vec<_>>>()?);
        }
        next = match json.get("parent") {
            Some(parent) => Some(parent.as_str()?.to_string()),
            None => None,
        };
    }
    Some(BlockModel {
        textures,
        elements: elements.unwrap_or_default(),
    })
}

fn texture(value: &Value) -> Option<Texture> {
    if let Some(text) = value.as_str() {
        return Some((text.to_string(), false));
    }
    let forced = value.get("force_translucent").and_then(Value::as_bool);
    let sprite = value.get("sprite")?.as_str()?.to_string();
    Some((sprite, forced.unwrap_or(false)))
}

fn numbers<const N: usize>(value: &Value) -> Option<[f32; N]> {
    let list = value.as_array()?;
    if list.len() != N {
        return None;
    }
    let mut out = [0.0; N];
    for (out, v) in out.iter_mut().zip(list) {
        *out = v.as_f64()? as f32;
    }
    Some(out)
}

fn side(name: &str) -> Option<Face> {
    match name {
        "bottom" => Some(Face::Down),
        _ => Face::ALL.into_iter().find(|f| f.name() == name),
    }
}

fn element(value: &Value) -> Option<Element> {
    let mut faces = Vec::new();
    for (name, face) in value.get("faces")?.as_object()? {
        let rotation = face.get("rotation").and_then(Value::as_i64).unwrap_or(0);
        faces.push(ElementFace {
            side: side(name)?,
            texture: face.get("texture")?.as_str()?.to_string(),
            uv: match face.get("uv") {
                Some(uv) => Some(numbers(uv)?),
                None => None,
            },
            rotation: rotation.rem_euclid(360) as u16,
            cull: face.get("cullface").and_then(Value::as_str).and_then(side),
            tintindex: face
                .get("tintindex")
                .and_then(Value::as_i64)
                .map(|n| n as i32),
        });
    }
    faces.sort_by_key(|f| f.side.index());
    let turn = match value.get("rotation") {
        Some(turn) => Some(element_turn(turn)?),
        None => None,
    };
    let light = value.get("light_emission").and_then(Value::as_u64);
    Some(Element {
        from: numbers(value.get("from")?)?,
        to: numbers(value.get("to")?)?,
        faces,
        turn,
        light: light.unwrap_or(0).min(15) as u8,
    })
}

/// Both forms of a rotation: one axis with its angle, or the three angles.
fn element_turn(value: &Value) -> Option<Turn> {
    let angle = |key: &str| value.get(key).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let mut angles = [angle("x"), angle("y"), angle("z")];
    if let Some(axis) = value.get("axis") {
        let at = ["x", "y", "z"].iter().position(|a| axis == a)?;
        angles = [0.0; 3];
        angles[at] = angle("angle");
    }
    let rescale = value.get("rescale").and_then(Value::as_bool);
    Some(Turn {
        origin: match value.get("origin") {
            Some(origin) => numbers(origin)?,
            None => [8.0; 3],
        },
        angles,
        rescale: rescale.unwrap_or(false),
    })
}
