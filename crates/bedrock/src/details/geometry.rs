//! The game's box geometry of entities: bones with cubes, read from its JSON files, and the six
//! faces of a cube with their place in the texture.
//!
//! Model coordinates are in 1/16 block. The front of a model is towards -z and its own right
//! hand side towards -x. Turns are in degrees about x, then y, then z.

use std::collections::HashMap;

use serde_json::Value;

/// How far a geometry is followed to its parents.
const MAX_DEPTH: usize = 16;

/// A turn and a shift: a point `p` goes to `m p + t`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Affine {
    m: [[f32; 3]; 3],
    t: [f32; 3],
}

impl Affine {
    pub(super) const IDENTITY: Affine = Affine {
        m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        t: [0.0; 3],
    };

    /// The turn of a bone or cube by `rotation` degrees about `pivot`.
    pub(super) fn about(pivot: [f32; 3], rotation: [f32; 3]) -> Affine {
        // The files count x and z the other way round than a right-handed turn.
        let [x, y, z] = [-rotation[0], rotation[1], -rotation[2]].map(|d| d.to_radians().sin_cos());
        let rx = [[1.0, 0.0, 0.0], [0.0, x.1, -x.0], [0.0, x.0, x.1]];
        let ry = [[y.1, 0.0, y.0], [0.0, 1.0, 0.0], [-y.0, 0.0, y.1]];
        let rz = [[z.1, -z.0, 0.0], [z.0, z.1, 0.0], [0.0, 0.0, 1.0]];
        let m = product(rz, product(ry, rx));
        let turned = Affine { m, t: [0.0; 3] }.point(pivot);
        Affine {
            m,
            t: std::array::from_fn(|a| pivot[a] - turned[a]),
        }
    }

    pub(super) fn point(&self, p: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|a| {
            self.m[a][0] * p[0] + self.m[a][1] * p[1] + self.m[a][2] * p[2] + self.t[a]
        })
    }

    /// This after `inner`.
    pub(super) fn after(&self, inner: &Affine) -> Affine {
        Affine {
            m: product(self.m, inner.m),
            t: self.point(inner.t),
        }
    }
}

fn product(a: [[f32; 3]; 3], b: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

/// One box of a bone.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Cube {
    pub origin: [f32; 3],
    pub size: [f32; 3],
    /// The top left corner of the box's unwrapped picture, in texture pixels.
    pub uv: [f32; 2],
    pub inflate: Option<f32>,
    pub mirror: Option<bool>,
    pub pivot: [f32; 3],
    pub rotation: [f32; 3],
}

/// One bone; an unset field is taken from the parent geometry.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Bone {
    /// The name in lower case.
    pub name: String,
    pub parent: Option<String>,
    pub pivot: Option<[f32; 3]>,
    pub rotation: Option<[f32; 3]>,
    pub mirror: Option<bool>,
    pub inflate: Option<f32>,
    pub never_render: Option<bool>,
    pub cubes: Option<Vec<Cube>>,
    /// Drops what the parent geometry gave this bone.
    reset: bool,
}

/// A geometry with everything it inherits.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Geometry {
    /// The size of the texture the `uv` of the cubes count in.
    pub texture: [f32; 2],
    pub bones: Vec<Bone>,
}

impl Geometry {
    /// The bone of this lower case name.
    pub(super) fn bone(&self, name: &str) -> Option<&Bone> {
        self.bones.iter().find(|b| b.name == name)
    }
}

/// One geometry as a file has it.
#[derive(Debug, Clone)]
struct Raw {
    parent: Option<String>,
    width: Option<f32>,
    height: Option<f32>,
    bones: Vec<Bone>,
}

/// The geometries of the files added.
#[derive(Debug, Default)]
pub(crate) struct Library {
    raw: HashMap<String, Raw>,
}

impl Library {
    /// Adds a file of either format; a geometry replaces an earlier one of the same name.
    pub(crate) fn add(&mut self, file: &Value) {
        let Some(map) = file.as_object() else {
            return;
        };
        // The newer format: a list, each with a description.
        if let Some(list) = map.get("minecraft:geometry").and_then(Value::as_array) {
            for geometry in list {
                let about = &geometry["description"];
                if let Some(name) = about["identifier"].as_str() {
                    self.insert(name, geometry, about, ["texture_width", "texture_height"]);
                }
            }
        }
        // The older format: one key per geometry, `name` or `name:parent`.
        for (key, geometry) in map {
            if key.starts_with("geometry.") {
                self.insert(key, geometry, geometry, ["texturewidth", "textureheight"]);
            }
        }
    }

    fn insert(&mut self, name: &str, geometry: &Value, about: &Value, size: [&str; 2]) {
        let (name, parent) = match name.split_once(':') {
            Some((name, parent)) => (name, Some(parent.to_string())),
            None => (name, None),
        };
        let number = |key: &str| about[key].as_f64().map(|v| v as f32);
        let bones = geometry["bones"].as_array();
        let raw = Raw {
            parent,
            width: number(size[0]),
            height: number(size[1]),
            bones: bones.into_iter().flatten().filter_map(bone).collect(),
        };
        self.raw.insert(name.to_string(), raw);
    }

    /// The geometry `name` with what it inherits; `None` when it or a parent is not there.
    pub(crate) fn resolve(&self, name: &str) -> Option<Geometry> {
        let mut chain = vec![self.raw.get(name)?];
        while let Some(parent) = &chain.last()?.parent {
            if chain.len() > MAX_DEPTH {
                return None;
            }
            chain.push(self.raw.get(parent)?);
        }
        let mut geometry = Geometry {
            texture: [64.0, 32.0],
            bones: Vec::new(),
        };
        for raw in chain.into_iter().rev() {
            geometry.texture[0] = raw.width.unwrap_or(geometry.texture[0]);
            geometry.texture[1] = raw.height.unwrap_or(geometry.texture[1]);
            for bone in &raw.bones {
                match geometry.bones.iter_mut().find(|b| b.name == bone.name) {
                    Some(old) => inherit(old, bone),
                    None => geometry.bones.push(bone.clone()),
                }
            }
        }
        Some(geometry)
    }
}

/// Puts what `new` says over `old`.
fn inherit(old: &mut Bone, new: &Bone) {
    if new.reset {
        old.cubes = None;
    }
    old.parent = new.parent.clone().or(old.parent.take());
    old.pivot = new.pivot.or(old.pivot);
    old.rotation = new.rotation.or(old.rotation);
    old.mirror = new.mirror.or(old.mirror);
    old.inflate = new.inflate.or(old.inflate);
    old.never_render = new.never_render.or(old.never_render);
    if new.cubes.is_some() {
        old.cubes.clone_from(&new.cubes);
    }
}

fn numbers<const N: usize>(value: &Value) -> Option<[f32; N]> {
    let list = value.as_array().filter(|l| l.len() == N)?;
    let mut out = [0.0; N];
    for (out, v) in out.iter_mut().zip(list) {
        *out = v.as_f64()? as f32;
    }
    Some(out)
}

fn bone(value: &Value) -> Option<Bone> {
    let cubes = value["cubes"].as_array();
    Some(Bone {
        name: value["name"].as_str()?.to_lowercase(),
        parent: value["parent"].as_str().map(str::to_lowercase),
        pivot: numbers(&value["pivot"]),
        rotation: numbers(&value["rotation"]),
        mirror: value["mirror"].as_bool(),
        inflate: value["inflate"].as_f64().map(|v| v as f32),
        never_render: value["neverRender"].as_bool(),
        // A cube with a picture per face is not needed here and is skipped.
        cubes: cubes.map(|list| list.iter().filter_map(cube).collect()),
        reset: value["reset"].as_bool() == Some(true),
    })
}

fn cube(value: &Value) -> Option<Cube> {
    Some(Cube {
        origin: numbers(&value["origin"])?,
        size: numbers(&value["size"])?,
        uv: numbers(&value["uv"])?,
        inflate: value["inflate"].as_f64().map(|v| v as f32),
        mirror: value["mirror"].as_bool(),
        pivot: numbers(&value["pivot"]).unwrap_or_default(),
        rotation: numbers(&value["rotation"]).unwrap_or_default(),
    })
}

/// One face of a cube.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CubeFace {
    /// Top left, top right, bottom right and bottom left as seen from outside.
    pub corners: [[f32; 3]; 4],
    /// `u0 v0 u1 v1` of its picture in texture pixels; `u0` is the greater one when mirrored.
    pub pixels: [f32; 4],
}

/// The faces of `cube`, grown by its inflate or else `inflate`, unwrapped from its `uv`:
/// front, its right side, its left side, back, top and bottom.
pub(crate) fn cube_faces(cube: &Cube, inflate: f32, mirror: bool) -> [CubeFace; 6] {
    let by = cube.inflate.unwrap_or(inflate);
    let mirror = cube.mirror.unwrap_or(mirror);
    let [x0, y0, z0] = cube.origin.map(|v| v - by);
    let [x1, y1, z1] = std::array::from_fn(|a| cube.origin[a] + cube.size[a] + by);
    let [w, h, d] = cube.size;
    let [u, v] = cube.uv;
    let turn = Affine::about(cube.pivot, cube.rotation);
    let face = |corners: [[f32; 3]; 4], [u, v, w, h]: [f32; 4]| CubeFace {
        corners: corners.map(|c| turn.point(c)),
        pixels: if mirror {
            [u + w, v, u, v + h]
        } else {
            [u, v, u + w, v + h]
        },
    };
    let (mut right, mut left) = ([u, v + d, d, h], [u + d + w, v + d, d, h]);
    if mirror {
        std::mem::swap(&mut right, &mut left);
    }
    [
        face(
            [[x0, y1, z0], [x1, y1, z0], [x1, y0, z0], [x0, y0, z0]],
            [u + d, v + d, w, h],
        ),
        face(
            [[x0, y1, z1], [x0, y1, z0], [x0, y0, z0], [x0, y0, z1]],
            right,
        ),
        face(
            [[x1, y1, z0], [x1, y1, z1], [x1, y0, z1], [x1, y0, z0]],
            left,
        ),
        face(
            [[x1, y1, z1], [x0, y1, z1], [x0, y0, z1], [x1, y0, z1]],
            [u + d + w + d, v + d, w, h],
        ),
        face(
            [[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]],
            [u + d, v, w, d],
        ),
        face(
            [[x0, y0, z1], [x1, y0, z1], [x1, y0, z0], [x0, y0, z0]],
            [u + d + w, v, w, d],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn near(a: [f32; 3], b: [f32; 3]) {
        assert!((0..3).all(|i| (a[i] - b[i]).abs() < 1e-4), "{a:?} {b:?}");
    }

    #[test]
    fn a_child_keeps_overrides_and_resets_the_bones_of_its_parent() {
        let mut library = Library::default();
        library.add(&json!({
            "format_version": "1.8.0",
            "geometry.base": {"bones": [
                {"name": "Body", "pivot": [0, 24, 0], "mirror": true,
                 "cubes": [{"origin": [0, 0, 0], "size": [1, 2, 3], "uv": [4, 5]}]},
                {"name": "head", "neverRender": true,
                 "cubes": [{"origin": [0, 0, 0], "size": [8, 8, 8], "uv": [0, 0]}]},
            ]},
            "geometry.grown:geometry.base": {"texturewidth": 64, "textureheight": 64, "bones": [
                {"name": "body", "inflate": 0.5},
                {"name": "head", "neverRender": false},
            ]},
            "geometry.top:geometry.grown": {"bones": [{"name": "head", "reset": true}]},
            "geometry.orphan:geometry.gone": {},
        }));
        let top = library.resolve("geometry.top").unwrap();
        assert_eq!(top.texture, [64.0, 64.0]);
        let body = top.bone("body").unwrap();
        assert_eq!((body.inflate, body.mirror), (Some(0.5), Some(true)));
        assert_eq!(body.pivot, Some([0.0, 24.0, 0.0]));
        assert_eq!(body.cubes.as_ref().unwrap()[0].uv, [4.0, 5.0]);
        let head = top.bone("head").unwrap();
        assert_eq!((&head.cubes, head.never_render), (&None, Some(false)));
        assert_eq!(library.resolve("geometry.orphan"), None);
        assert_eq!(library.resolve("geometry.gone"), None);
    }

    #[test]
    fn the_newer_format_is_read() {
        let mut library = Library::default();
        library.add(&json!({"minecraft:geometry": [{
            "description": {"identifier": "geometry.a", "texture_width": 128, "texture_height": 16},
            "bones": [{"name": "b", "parent": "Root", "rotation": [1, 2, 3], "cubes": [
                {"origin": [1, 2, 3], "size": [4, 5, 6], "uv": [7, 8], "inflate": 0.25,
                 "mirror": true, "pivot": [1, 1, 1], "rotation": [0, 90, 0]},
                {"origin": [0, 0, 0], "size": [1, 1, 1], "uv": {"north": {"uv": [0, 0]}}},
            ]}],
        }]}));
        let got = library.resolve("geometry.a").unwrap();
        assert_eq!(got.texture, [128.0, 16.0]);
        let bone = got.bone("b").unwrap();
        assert_eq!(bone.parent.as_deref(), Some("root"));
        assert_eq!(bone.rotation, Some([1.0, 2.0, 3.0]));
        let cubes = bone.cubes.as_ref().unwrap();
        assert_eq!(cubes.len(), 1);
        assert_eq!(
            (cubes[0].inflate, cubes[0].mirror),
            (Some(0.25), Some(true))
        );
    }

    #[test]
    fn turns_go_about_the_pivot() {
        let pivot = [2.0, 10.0, 0.0];
        let below = [2.0, 9.0, 0.0];
        // A negative x turn swings what hangs down to the front (-z).
        near(
            Affine::about(pivot, [-90.0, 0.0, 0.0]).point(below),
            [2.0, 10.0, -1.0],
        );
        // A positive z turn swings it to the model's right (-x).
        near(
            Affine::about(pivot, [0.0, 0.0, 90.0]).point(below),
            [1.0, 10.0, 0.0],
        );
        // A positive y turn brings the front to the model's right.
        near(
            Affine::about(pivot, [0.0, 90.0, 0.0]).point([2.0, 10.0, -1.0]),
            [1.0, 10.0, 0.0],
        );
        // x first, then y.
        near(
            Affine::about(pivot, [-90.0, 90.0, 0.0]).point(below),
            [1.0, 10.0, 0.0],
        );
        let both = Affine::about([0.0; 3], [0.0, 90.0, 0.0])
            .after(&Affine::about(pivot, [0.0, 0.0, 90.0]));
        near(both.point(below), [0.0, 10.0, -1.0]);
    }

    fn plain_cube() -> Cube {
        Cube {
            origin: [0.0; 3],
            size: [2.0, 3.0, 4.0],
            uv: [10.0, 20.0],
            inflate: None,
            mirror: None,
            pivot: [0.0; 3],
            rotation: [0.0; 3],
        }
    }

    #[test]
    fn a_box_unwraps_mirrors_and_inflates() {
        let faces = cube_faces(&plain_cube(), 0.0, false);
        assert_eq!(
            faces.map(|f| f.pixels),
            [
                [14.0, 24.0, 16.0, 27.0],
                [10.0, 24.0, 14.0, 27.0],
                [16.0, 24.0, 20.0, 27.0],
                [20.0, 24.0, 22.0, 27.0],
                [14.0, 20.0, 16.0, 24.0],
                [16.0, 20.0, 18.0, 24.0],
            ]
        );
        let mirrored = cube_faces(&plain_cube(), 0.0, true);
        assert_eq!(mirrored[0].pixels, [16.0, 24.0, 14.0, 27.0]);
        assert_eq!(mirrored[1].pixels, [20.0, 24.0, 16.0, 27.0]);
        assert_eq!(mirrored[2].pixels, [14.0, 24.0, 10.0, 27.0]);
        // The size of the picture does not grow with the box; the cube's own value wins.
        let grown = cube_faces(&plain_cube(), 1.0, false);
        assert_eq!(grown[0].corners[0], [-1.0, 4.0, -1.0]);
        assert_eq!(grown[0].corners[2], [3.0, -1.0, -1.0]);
        assert_eq!(grown[0].pixels, faces[0].pixels);
        let own = Cube {
            inflate: Some(0.5),
            ..plain_cube()
        };
        assert_eq!(
            cube_faces(&own, 1.0, false)[0].corners[0],
            [-0.5, 3.5, -0.5]
        );
    }

    #[test]
    fn a_turned_box_has_turned_corners() {
        let cube = Cube {
            pivot: [1.0, 0.0, 0.0],
            rotation: [0.0, 90.0, 0.0],
            ..plain_cube()
        };
        let front = cube_faces(&cube, 0.0, false)[0].corners;
        // The front, at z 0 and x 0 to 2, now lies at x 1, z 1 to -1.
        near(front[0], [1.0, 3.0, 1.0]);
        near(front[1], [1.0, 3.0, -1.0]);
        near(front[2], [1.0, 0.0, -1.0]);
        near(front[3], [1.0, 0.0, 1.0]);
    }
}
