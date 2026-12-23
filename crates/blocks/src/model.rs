//! Block models, materials and the registry that maps block states to models.

use std::collections::HashMap;

use world::BlockState;

use crate::{Face, Rgb};

/// How a surface lets light through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Opacity {
    /// Hides what is behind it.
    Opaque,
    /// Fully solid or fully clear per texel (alpha test).
    Cutout,
    /// Partly clear (alpha blend).
    Blend,
}

/// The fluid a part is filled with, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Medium {
    /// No fluid.
    None,
    /// Water.
    Water,
    /// Lava.
    Lava,
}

/// What a part is made of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    /// How the surface lets light through.
    pub opacity: Opacity,
    /// The game's light level (0 to 15) of a part that gives off light; 0 for a part that does not.
    pub emission: f32,
    /// The fluid the part holds.
    pub medium: Medium,
    /// True when light treats the surface as facing up whatever its real normal is (upright
    /// plants, which would otherwise be far too dark). Drawing for the eye ignores it.
    pub shade_up: bool,
    /// The index of refraction of a see-through part (water 1.33, glass 1.5); 0 for none.
    pub ior: f32,
}

impl Material {
    /// A material of `opacity` with no emission and no fluid.
    pub fn plain(opacity: Opacity) -> Material {
        Material {
            opacity,
            emission: 0.0,
            medium: Medium::None,
            shade_up: false,
            ior: 0.0,
        }
    }
}

/// Which biome colour (or fixed colour) multiplies a texture; the colours come later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tint {
    /// No tint.
    None,
    /// The biome grass colour.
    Grass,
    /// The biome foliage colour.
    Foliage,
    /// The fixed birch leaf colour.
    Birch,
    /// The fixed evergreen (spruce) leaf colour.
    Evergreen,
    /// The biome dry foliage colour (leaf litter).
    DryFoliage,
    /// The biome water colour.
    Water,
    /// A fixed colour.
    Fixed(Rgb),
}

/// One face of a part.
///
/// Texture convention, for every renderer: the image has columns `u` (0 to 16, left to right)
/// and rows `v` (0 to 16, top to bottom). They map onto a face as seen by a viewer outside it:
///
/// - Side faces, with the image top towards +y: on South (+z) `u` runs along +x; on North (-z)
///   along -x; on East (+x) along -z; on West (-x) along +z.
/// - Up (+y), seen from above with North at the image top: `u` along +x, `v` along +z.
/// - Down (-y), seen from below with North at the image top: `u` along -x, `v` along +z.
///
/// `uv` selects the part of the image mapped across the face, in texels of a 16-texel image
/// (scale for larger images). `rotation` turns the selected image clockwise as the viewer sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelFace {
    /// The texture file key; empty means "draw magenta" (the fallback model).
    pub image: String,
    /// The overlay colour: the texture's alpha is a mask, and where alpha > 0 the colour (later
    /// the biome colour of `tint`) is applied. The face itself stays opaque.
    pub overlay: Option<Rgb>,
    /// `u0 v0 u1 v1` in texels, 0 to 16.
    pub uv: [f32; 4],
    /// Clockwise turn of the image on the face as seen from outside: 0, 90, 180 or 270.
    pub rotation: u16,
    /// The tint.
    pub tint: Tint,
    /// The neighbour direction that hides this face when that neighbour is a full opaque block.
    pub cull: Option<Face>,
    /// True when the image looks the same whatever its rotation.
    pub isotropic: bool,
}

impl ModelFace {
    /// A face showing the whole of `image`, with no overlay, rotation, tint or culling.
    pub fn new(image: impl Into<String>) -> ModelFace {
        ModelFace {
            image: image.into(),
            overlay: None,
            uv: [0.0, 0.0, 16.0, 16.0],
            rotation: 0,
            tint: Tint::None,
            cull: None,
            isotropic: false,
        }
    }
}

/// The geometry of one part.
// Models are built once per distinct state, so the size of the box variant does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// An axis-aligned box.
    Box {
        /// The low corner, in 1/16 block (0 to 16).
        min: [f32; 3],
        /// The high corner, in 1/16 block (0 to 16).
        max: [f32; 3],
        /// The faces in [`Face::ALL`] order; `None` means no face there.
        faces: [Option<ModelFace>; 6],
    },
    /// One flat quad, visible from both sides (from the back the image is seen mirrored, with the same texel at each point).
    Quad {
        /// The corners in 1/16 block, in the order top-left, top-right, bottom-right,
        /// bottom-left as seen from the front side. The front side is the one from which that
        /// order runs clockwise.
        corners: [[f32; 3]; 4],
        /// The face; its `cull` is always `None`. The image `u` runs from the first corner to
        /// the second and `v` from the first to the fourth.
        face: ModelFace,
    },
    /// A liquid column from y 0 up to a sloped top, over the whole cell (0 to 16 in x and z).
    ///
    /// The top is two flat triangles split along the line from the north-west to the south-east
    /// corner. Every surface is seen from outside only.
    Liquid {
        /// The height of the top at the corners north-west (x 0, z 0), north-east (x 16, z 0),
        /// south-east (x 16, z 16) and south-west (x 0, z 16), in 1/16 block.
        heights: [f32; 4],
        /// The unit vector (x, z) the top runs downhill, from [`crate::surface::liquid_flow`];
        /// `None` for a flat or saddle top. The up face then shows its image turned that way.
        flow: Option<[f32; 2]>,
        /// The faces in [`Face::ALL`] order: the sides and the bottom are the faces of a full
        /// cell with `uv` 0 0 16 16, the up face is shown on both top triangles.
        faces: [Option<ModelFace>; 6],
    },
}

/// One part of a model: a shape and what it is made of.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// The geometry.
    pub shape: Shape,
    /// What the part is made of.
    pub material: Material,
}

impl Part {
    /// A box part.
    pub fn boxed(
        min: [f32; 3],
        max: [f32; 3],
        faces: [Option<ModelFace>; 6],
        material: Material,
    ) -> Part {
        Part {
            shape: Shape::Box { min, max, faces },
            material,
        }
    }

    /// A box part whose faces show the part of their image that matches their position.
    ///
    /// The `uv` of every present face is set from `min` and `max` by the convention on
    /// [`ModelFace`]: on a side face `u` follows the horizontal coordinate along the face's `u`
    /// direction and `v = 16 - y`; on Up and Down `u` and `v` come from x and z.
    pub fn boxed_placed(
        min: [f32; 3],
        max: [f32; 3],
        mut faces: [Option<ModelFace>; 6],
        material: Material,
    ) -> Part {
        for face in Face::ALL {
            let Some(f) = faces[face.index()].as_mut() else {
                continue;
            };
            let (v0, v1) = (16.0 - max[1], 16.0 - min[1]);
            f.uv = match face {
                Face::South => [min[0], v0, max[0], v1],
                Face::North => [16.0 - max[0], v0, 16.0 - min[0], v1],
                Face::East => [16.0 - max[2], v0, 16.0 - min[2], v1],
                Face::West => [min[2], v0, max[2], v1],
                Face::Up => [min[0], min[2], max[0], max[2]],
                Face::Down => [16.0 - max[0], min[2], 16.0 - min[0], max[2]],
            };
        }
        Part::boxed(min, max, faces, material)
    }

    /// A quad part; the face's `cull` is cleared.
    pub fn quad(corners: [[f32; 3]; 4], mut face: ModelFace, material: Material) -> Part {
        face.cull = None;
        Part {
            shape: Shape::Quad { corners, face },
            material,
        }
    }

    /// The faces of the part: up to six for a box or a liquid, one for a quad.
    pub fn model_faces(&self) -> impl Iterator<Item = &ModelFace> {
        let (boxed, quad) = match &self.shape {
            Shape::Box { faces, .. } | Shape::Liquid { faces, .. } => (Some(faces), None),
            Shape::Quad { face, .. } => (None, Some(face)),
        };
        boxed.into_iter().flatten().flatten().chain(quad)
    }
}

/// A full block from six faces (in [`Face::ALL`] order); each face is culled by its own direction.
pub fn cube_part(faces: [ModelFace; 6], material: Material) -> Part {
    let mut i = 0;
    let faces = faces.map(|mut f| {
        f.cull = Some(Face::ALL[i]);
        i += 1;
        Some(f)
    });
    Part::boxed([0.0; 3], [16.0; 3], faces, material)
}

/// The corners of a vertical quad from (`x0`, `z0`) to (`x1`, `z1`), from y 0 to `height`.
fn vertical_quad(x0: f32, z0: f32, x1: f32, z1: f32, height: f32, face: &ModelFace) -> Shape {
    // For a height below 16 the quad shows the lower part of the image.
    let mut face = face.clone();
    face.cull = None;
    if height < 16.0 {
        face.uv = [face.uv[0], 16.0 - height, face.uv[2], 16.0];
    }
    Shape::Quad {
        corners: [
            [x0, height, z0],
            [x1, height, z1],
            [x1, 0.0, z1],
            [x0, 0.0, z0],
        ],
        face,
    }
}

/// Two vertical quads along the diagonals of the block (corners at 0.8 and 15.2), from y 0 to
/// `height`; for a height below 16 each shows the lower part of the image.
pub fn cross(height: f32, face: &ModelFace) -> [Shape; 2] {
    [
        vertical_quad(0.8, 0.8, 15.2, 15.2, height, face),
        vertical_quad(0.8, 15.2, 15.2, 0.8, height, face),
    ]
}

/// Four vertical quads, 16 high: two at x = 4 and x = 12 spanning z 0 to 16, two at z = 4 and
/// z = 12 spanning x 0 to 16.
pub fn crop(face: &ModelFace) -> [Shape; 4] {
    [
        vertical_quad(4.0, 0.0, 4.0, 16.0, 16.0, face),
        vertical_quad(12.0, 0.0, 12.0, 16.0, 16.0, face),
        vertical_quad(0.0, 4.0, 16.0, 4.0, 16.0, face),
        vertical_quad(0.0, 12.0, 16.0, 12.0, 16.0, face),
    ]
}

/// A model of the given shapes, all of one material.
pub fn model_of(shapes: impl IntoIterator<Item = Shape>, material: Material) -> Model {
    Model {
        parts: shapes
            .into_iter()
            .map(|shape| Part { shape, material })
            .collect(),
        fallback: false,
    }
}

/// The corners of one face of the box from `min` to `max`, in the order of [`Shape::Quad`] as
/// seen from outside, with the image directions of the convention on [`ModelFace`].
fn box_face_corners(face: Face, min: [f32; 3], max: [f32; 3]) -> [[f32; 3]; 4] {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    match face {
        Face::South => [[x0, y1, z1], [x1, y1, z1], [x1, y0, z1], [x0, y0, z1]],
        Face::North => [[x1, y1, z0], [x0, y1, z0], [x0, y0, z0], [x1, y0, z0]],
        Face::East => [[x1, y1, z1], [x1, y1, z0], [x1, y0, z0], [x1, y0, z1]],
        Face::West => [[x0, y1, z0], [x0, y1, z1], [x0, y0, z1], [x0, y0, z0]],
        Face::Up => [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
        Face::Down => [[x1, y0, z0], [x0, y0, z0], [x0, y0, z1], [x1, y0, z1]],
    }
}

/// Turns a point by `angle` radians (right-handed) about the line through `pivot` along the unit
/// vector `axis`.
fn rotate_about(p: [f32; 3], pivot: [f32; 3], axis: [f32; 3], angle: f32) -> [f32; 3] {
    let v: [f32; 3] = std::array::from_fn(|i| p[i] - pivot[i]);
    let (s, c) = angle.sin_cos();
    let k = axis;
    let kxv = [
        k[1] * v[2] - k[2] * v[1],
        k[2] * v[0] - k[0] * v[2],
        k[0] * v[1] - k[1] * v[0],
    ];
    let kdv = k[0] * v[0] + k[1] * v[1] + k[2] * v[2];
    std::array::from_fn(|i| v[i] * c + kxv[i] * s + k[i] * kdv * (1.0 - c) + pivot[i])
}

/// A box part as six quads (one per present face), turned by `angle` radians about the line
/// through `pivot` along the unit vector `axis`. Each face keeps its image, region and
/// rotation; the culling is dropped. A part that is not a box gives no quads.
pub fn tilted_box(part: &Part, pivot: [f32; 3], axis: [f32; 3], angle: f32) -> Vec<Part> {
    let Shape::Box { min, max, faces } = &part.shape else {
        return Vec::new();
    };
    Face::ALL
        .into_iter()
        .filter_map(|face| {
            let f = faces[face.index()].as_ref()?;
            let corners =
                box_face_corners(face, *min, *max).map(|c| rotate_about(c, pivot, axis, angle));
            Some(Part::quad(corners, f.clone(), part.material))
        })
        .collect()
}

/// Turns a point of the block (0 to 16) about the block centre so that the block's up (+y)
/// points along `up`.
fn turn_point(p: [f32; 3], up: Face) -> [f32; 3] {
    let [x, y, z] = p.map(|v| v - 8.0);
    let r = match up {
        Face::Up => [x, y, z],
        Face::Down => [x, -y, -z],
        Face::North => [x, z, -y],
        Face::South => [x, -z, y],
        Face::East => [y, -x, z],
        Face::West => [-y, x, z],
    };
    r.map(|v| v + 8.0)
}

/// The shape of a block: a list of parts.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// The parts; none for air.
    pub parts: Vec<Part>,
    /// True for the stand-in model of a block that has no real model yet.
    pub fallback: bool,
}

impl Model {
    /// The model of air: no parts.
    pub fn air() -> Model {
        Model {
            parts: Vec::new(),
            fallback: false,
        }
    }

    /// A full cube of six faces.
    pub fn cube(faces: [ModelFace; 6], material: Material) -> Model {
        Model {
            parts: vec![cube_part(faces, material)],
            fallback: false,
        }
    }

    /// The model turned about the block centre so that its up points along `up`.
    ///
    /// Only models made of quads can be turned; `None` when a box part is present and `up` is not
    /// [`Face::Up`] (which returns a copy).
    pub fn turned_up(&self, up: Face) -> Option<Model> {
        if up == Face::Up {
            return Some(self.clone());
        }
        let mut parts = Vec::with_capacity(self.parts.len());
        for part in &self.parts {
            let Shape::Quad { corners, face } = &part.shape else {
                // A liquid is never turned.
                if matches!(part.shape, Shape::Liquid { .. }) {
                    parts.push(part.clone());
                    continue;
                }
                return None;
            };
            parts.push(Part {
                shape: Shape::Quad {
                    corners: corners.map(|c| turn_point(c, up)),
                    face: face.clone(),
                },
                material: part.material,
            });
        }
        Some(Model {
            parts,
            fallback: self.fallback,
        })
    }

    /// The stand-in model: one opaque box whose faces have an empty image (drawn magenta).
    pub fn fallback() -> Model {
        let mut model = Model::cube(
            std::array::from_fn(|_| ModelFace::new("")),
            Material::plain(Opacity::Opaque),
        );
        model.fallback = true;
        model
    }
}

/// The shape family of a block name; each family is built by one rule set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Family {
    Air,
    Cube,
    Leaves,
    Liquid,
    Slab,
    Stairs,
    Wall,
    FenceGate,
    Fence,
    PaneBars,
    Door,
    Trapdoor,
    Torch,
    Carpet,
    SnowLayer,
    Rail,
    Crop,
    DoublePlant,
    CrossPlant,
    FlatCover,
    WallFan,
    SignBanner,
    ButtonPlateLever,
    /// Pistons, sticky pistons and their arms.
    Piston,
    /// Observers, dispensers, droppers and crafters: cubes with a front.
    FacingCube,
    /// Hoppers.
    Hopper,
    /// Repeaters and comparators.
    RedstoneGate,
    /// Beds: one half per cell.
    Bed,
    /// Chests, trapped, ender and copper chests, drawn single.
    Chest,
    /// Campfires and soul campfires.
    Campfire,
    /// Fire and soul fire.
    Fire,
    /// Chains.
    Chain,
    /// Sculk sensors, calibrated sculk sensors and sculk shriekers.
    Sculk,
    /// Stonecutters.
    Stonecutter,
    /// End portal frames.
    EndPortalFrame,
    /// Daylight detectors, normal and inverted.
    DaylightDetector,
    /// Monster spawners and trial spawners.
    Spawner,
    /// Beacons.
    Beacon,
    /// Vaults.
    Vault,
    /// Shelves (not the chiseled bookshelf).
    Shelf,
    /// Item frames and glow item frames.
    ItemFrame,
    Special,
    Unknown,
}

impl Family {
    /// Every family, in declaration order.
    pub const ALL: [Family; 43] = [
        Family::Air,
        Family::Cube,
        Family::Leaves,
        Family::Liquid,
        Family::Slab,
        Family::Stairs,
        Family::Wall,
        Family::FenceGate,
        Family::Fence,
        Family::PaneBars,
        Family::Door,
        Family::Trapdoor,
        Family::Torch,
        Family::Carpet,
        Family::SnowLayer,
        Family::Rail,
        Family::Crop,
        Family::DoublePlant,
        Family::CrossPlant,
        Family::FlatCover,
        Family::WallFan,
        Family::SignBanner,
        Family::ButtonPlateLever,
        Family::Piston,
        Family::FacingCube,
        Family::Hopper,
        Family::RedstoneGate,
        Family::Bed,
        Family::Chest,
        Family::Campfire,
        Family::Fire,
        Family::Chain,
        Family::Sculk,
        Family::Stonecutter,
        Family::EndPortalFrame,
        Family::DaylightDetector,
        Family::Spawner,
        Family::Beacon,
        Family::Vault,
        Family::Shelf,
        Family::ItemFrame,
        Family::Special,
        Family::Unknown,
    ];

    /// The family with this snake_case name.
    pub fn from_name(name: &str) -> Option<Family> {
        Family::ALL.into_iter().find(|f| f.name() == name)
    }

    /// The snake_case name.
    pub fn name(self) -> &'static str {
        match self {
            Family::Air => "air",
            Family::Cube => "cube",
            Family::Leaves => "leaves",
            Family::Liquid => "liquid",
            Family::Slab => "slab",
            Family::Stairs => "stairs",
            Family::Wall => "wall",
            Family::FenceGate => "fence_gate",
            Family::Fence => "fence",
            Family::PaneBars => "pane_bars",
            Family::Door => "door",
            Family::Trapdoor => "trapdoor",
            Family::Torch => "torch",
            Family::Carpet => "carpet",
            Family::SnowLayer => "snow_layer",
            Family::Rail => "rail",
            Family::Crop => "crop",
            Family::DoublePlant => "double_plant",
            Family::CrossPlant => "cross_plant",
            Family::FlatCover => "flat_cover",
            Family::WallFan => "wall_fan",
            Family::SignBanner => "sign_banner",
            Family::ButtonPlateLever => "button_plate_lever",
            Family::Piston => "piston",
            Family::FacingCube => "facing_cube",
            Family::Hopper => "hopper",
            Family::RedstoneGate => "redstone_gate",
            Family::Bed => "bed",
            Family::Chest => "chest",
            Family::Campfire => "campfire",
            Family::Fire => "fire",
            Family::Chain => "chain",
            Family::Sculk => "sculk",
            Family::Stonecutter => "stonecutter",
            Family::EndPortalFrame => "end_portal_frame",
            Family::DaylightDetector => "daylight_detector",
            Family::Spawner => "spawner",
            Family::Beacon => "beacon",
            Family::Vault => "vault",
            Family::Shelf => "shelf",
            Family::ItemFrame => "item_frame",
            Family::Special => "special",
            Family::Unknown => "unknown",
        }
    }
}

/// The index of a model in a [`Registry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModelId(pub u32);

/// What the neighbours of a cell change in its models: one small value per layer.
///
/// The edition crate decides what the values mean (for example a stair corner or a full-height
/// liquid); 0 means "no change", the model of the state alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Context {
    /// The context of the layer-0 state.
    pub layer0: u32,
    /// The context of the layer-1 state.
    pub layer1: u32,
}

impl Context {
    /// No neighbour changes anything.
    pub const NONE: Context = Context {
        layer0: 0,
        layer1: 0,
    };
}

/// Every model built so far: one per distinct block state and context, and one per distinct cell
/// pair.
#[derive(Debug, Default)]
pub struct Registry {
    models: Vec<(Family, Model)>,
    /// The block states each model was built from, in the order of `models` (two for a pair).
    states: Vec<Vec<BlockState>>,
    ids: HashMap<BlockState, ModelId>,
    /// Models of states with a context other than 0.
    in_context: HashMap<(BlockState, u32), ModelId>,
    /// Combined models of two-layer cells, keyed by the one-state models of the two layers.
    pairs: HashMap<(ModelId, ModelId), ModelId>,
}

impl Registry {
    /// An empty registry.
    pub fn new() -> Registry {
        Registry::default()
    }

    /// The model id of `state`; `build` runs only the first time a state is seen.
    pub fn model(
        &mut self,
        state: &BlockState,
        build: impl FnOnce(&BlockState) -> (Family, Model),
    ) -> ModelId {
        if let Some(&id) = self.ids.get(state) {
            return id;
        }
        let id = ModelId(u32::try_from(self.models.len()).expect("fewer than 2^32 models"));
        self.models.push(build(state));
        self.states.push(vec![state.clone()]);
        self.ids.insert(state.clone(), id);
        id
    }

    /// The model id of `state` in context `ctx`; `build` runs only the first time the pair is
    /// seen. Context 0 is the same model as [`Registry::model`] gives.
    pub fn model_in(
        &mut self,
        state: &BlockState,
        ctx: u32,
        build: impl FnOnce(&BlockState, u32) -> (Family, Model),
    ) -> ModelId {
        if ctx == 0 {
            return self.model(state, |s| build(s, 0));
        }
        let key = (state.clone(), ctx);
        if let Some(&id) = self.in_context.get(&key) {
            return id;
        }
        let id = ModelId(u32::try_from(self.models.len()).expect("fewer than 2^32 models"));
        self.models.push(build(state, ctx));
        self.states.push(vec![state.clone()]);
        self.in_context.insert(key, id);
        id
    }

    /// The model id of a cell without neighbour context; see [`Registry::cell_in`].
    pub fn cell(
        &mut self,
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        mut build: impl FnMut(&BlockState) -> (Family, Model),
    ) -> ModelId {
        self.cell_in(layer0, layer1, Context::NONE, |s, _| build(s))
    }

    /// The model id of a cell: layer 0 alone when layer 1 is `None` or air, else one model made
    /// of the parts of layer 0 followed by the parts of layer 1, built once per distinct key.
    ///
    /// Each layer's model is the one of its state in its part of `ctx`. The combined model is a
    /// fallback when either layer's model is one; its family is layer 0's. When both layers are
    /// liquids the cell's model is layer 0's alone.
    pub fn cell_in(
        &mut self,
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        ctx: Context,
        mut build: impl FnMut(&BlockState, u32) -> (Family, Model),
    ) -> ModelId {
        let first = self.model_in(layer0, ctx.layer0, &mut build);
        let Some(layer1) = layer1.filter(|s| !s.is_air()) else {
            return first;
        };
        let second = self.model_in(layer1, ctx.layer1, &mut build);
        if self.family(first) == Family::Liquid && self.family(second) == Family::Liquid {
            return first;
        }
        if let Some(&id) = self.pairs.get(&(first, second)) {
            return id;
        }
        let (family, a) = &self.models[first.0 as usize];
        let (_, b) = &self.models[second.0 as usize];
        let mut parts = a.parts.clone();
        parts.extend(b.parts.iter().cloned());
        let combined = Model {
            parts,
            fallback: a.fallback || b.fallback,
        };
        let family = *family;
        let mut states = self.states[first.0 as usize].clone();
        states.extend(self.states[second.0 as usize].iter().cloned());
        let id = ModelId(u32::try_from(self.models.len()).expect("fewer than 2^32 models"));
        self.models.push((family, combined));
        self.states.push(states);
        self.pairs.insert((first, second), id);
        id
    }

    /// Adds a model that is not built from a state, such as one with parts added for one cell;
    /// `states` are those of the model it was made from.
    pub fn add(&mut self, family: Family, model: Model, states: Vec<BlockState>) -> ModelId {
        let id = ModelId(u32::try_from(self.models.len()).expect("fewer than 2^32 models"));
        self.models.push((family, model));
        self.states.push(states);
        id
    }

    /// The model with this id.
    pub fn get(&self, id: ModelId) -> &Model {
        &self.models[id.0 as usize].1
    }

    /// The block states the model with this id was built from: one, or two for a two-layer cell.
    pub fn states(&self, id: ModelId) -> &[BlockState] {
        &self.states[id.0 as usize]
    }

    /// The family of the model with this id.
    pub fn family(&self, id: ModelId) -> Family {
        self.models[id.0 as usize].0
    }

    /// The number of distinct models.
    pub fn len(&self) -> usize {
        self.models.len()
    }

    /// True when no model has been built.
    pub fn is_empty(&self) -> bool {
        self.models.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world::PropValue;

    fn faces() -> [ModelFace; 6] {
        Face::ALL.map(|f| ModelFace::new(format!("tex_{}", f.name())))
    }

    #[test]
    fn cube_faces_are_culled_by_their_own_direction() {
        let part = cube_part(faces(), Material::plain(Opacity::Opaque));
        let Shape::Box { min, max, faces } = &part.shape else {
            panic!("a cube part is a box");
        };
        assert_eq!(*min, [0.0; 3]);
        assert_eq!(*max, [16.0; 3]);
        for face in Face::ALL {
            let f = faces[face.index()].as_ref().unwrap();
            assert_eq!(f.cull, Some(face));
            assert_eq!(f.image, format!("tex_{}", face.name()));
            assert_eq!(f.uv, [0.0, 0.0, 16.0, 16.0]);
        }
    }

    #[test]
    fn cube_model_is_real() {
        let m = Model::cube(faces(), Material::plain(Opacity::Cutout));
        assert!(!m.fallback);
        assert_eq!(m.parts.len(), 1);
        assert_eq!(m.parts[0].material.opacity, Opacity::Cutout);
        assert_eq!(m.parts[0].material.emission, 0.0);
        assert_eq!(m.parts[0].material.medium, Medium::None);
    }

    #[test]
    fn fallback_and_air() {
        let f = Model::fallback();
        assert!(f.fallback);
        assert_eq!(f.parts.len(), 1);
        assert_eq!(f.parts[0].material.opacity, Opacity::Opaque);
        assert_eq!(f.parts[0].model_faces().count(), 6);
        assert!(f.parts[0].model_faces().all(|x| x.image.is_empty()));
        let a = Model::air();
        assert!(a.parts.is_empty());
        assert!(!a.fallback);
    }

    fn quad_corners(shape: &Shape) -> [[f32; 3]; 4] {
        match shape {
            Shape::Quad { corners, .. } => *corners,
            Shape::Box { .. } | Shape::Liquid { .. } => panic!("expected a quad"),
        }
    }

    #[test]
    fn cross_corners_and_uv() {
        let mut face = ModelFace::new("plant");
        face.cull = Some(Face::Up);
        let [a, b] = cross(16.0, &face);
        assert_eq!(
            quad_corners(&a),
            [
                [0.8, 16.0, 0.8],
                [15.2, 16.0, 15.2],
                [15.2, 0.0, 15.2],
                [0.8, 0.0, 0.8]
            ]
        );
        assert_eq!(
            quad_corners(&b),
            [
                [0.8, 16.0, 15.2],
                [15.2, 16.0, 0.8],
                [15.2, 0.0, 0.8],
                [0.8, 0.0, 15.2]
            ]
        );
        for shape in [&a, &b] {
            let Shape::Quad { face, .. } = shape else {
                panic!("quad")
            };
            assert_eq!(face.cull, None);
            assert_eq!(face.uv, [0.0, 0.0, 16.0, 16.0]);
        }
        // A short plant shows the lower part of the image.
        let [low, _] = cross(6.0, &face);
        let Shape::Quad { corners, face } = &low else {
            panic!("quad")
        };
        assert_eq!(corners[0][1], 6.0);
        assert_eq!(corners[3][1], 0.0);
        assert_eq!(face.uv, [0.0, 10.0, 16.0, 16.0]);
    }

    #[test]
    fn crop_corners() {
        let shapes = crop(&ModelFace::new("crop"));
        let xs = |i: usize| quad_corners(&shapes[i]);
        assert_eq!(
            xs(0),
            [
                [4.0, 16.0, 0.0],
                [4.0, 16.0, 16.0],
                [4.0, 0.0, 16.0],
                [4.0, 0.0, 0.0]
            ]
        );
        assert_eq!(xs(1)[0], [12.0, 16.0, 0.0]);
        assert_eq!(xs(1)[1], [12.0, 16.0, 16.0]);
        assert_eq!(xs(2)[0], [0.0, 16.0, 4.0]);
        assert_eq!(xs(2)[1], [16.0, 16.0, 4.0]);
        assert_eq!(xs(3)[0], [0.0, 16.0, 12.0]);
        assert_eq!(xs(3)[2], [16.0, 0.0, 12.0]);
    }

    #[test]
    fn turning_a_quad_model() {
        let m = model_of(
            cross(16.0, &ModelFace::new("p")),
            Material::plain(Opacity::Cutout),
        );
        assert_eq!(m.turned_up(Face::Up).unwrap(), m);
        let corner = |m: &Model| quad_corners(&m.parts[0].shape)[0];
        // The top-left corner (0.8, 16, 0.8) goes to wherever the model's top goes.
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4);
        let down = m.turned_up(Face::Down).unwrap();
        assert!(near(corner(&down), [0.8, 0.0, 15.2]));
        let north = m.turned_up(Face::North).unwrap();
        assert!(near(corner(&north), [0.8, 0.8, 0.0]));
        let south = m.turned_up(Face::South).unwrap();
        assert!(near(corner(&south), [0.8, 15.2, 16.0]));
        let east = m.turned_up(Face::East).unwrap();
        assert!(near(corner(&east), [16.0, 15.2, 0.8]));
        let west = m.turned_up(Face::West).unwrap();
        assert!(near(corner(&west), [0.0, 0.8, 0.8]));
        // The material and faces stay; a model with a box cannot be turned.
        assert_eq!(down.parts[0].material, m.parts[0].material);
        assert_eq!(down.parts.len(), 2);
        assert!(
            Model::cube(faces(), Material::plain(Opacity::Opaque))
                .turned_up(Face::Down)
                .is_none()
        );
    }

    #[test]
    fn tilted_box_turns_each_face_about_the_pivot() {
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4);
        let opaque = Material::plain(Opacity::Opaque);
        let mut some = faces().map(Some);
        some[Face::Down.index()] = None;
        let part = Part::boxed_placed([7.0, 0.0, 7.0], [9.0, 10.0, 9.0], some, opaque);
        // A quarter turn about the x axis through (y 0, z 8): +y goes to +z.
        let quads = tilted_box(
            &part,
            [8.0, 0.0, 8.0],
            [1.0, 0.0, 0.0],
            std::f32::consts::FRAC_PI_2,
        );
        assert_eq!(quads.len(), 5);
        // The South face (z 9) from its top-left corner: (7, 10, 9) goes to (7, -1, 18).
        let south = quads
            .iter()
            .find(|q| matches!(&q.shape, Shape::Quad { face, .. } if face.image == "tex_south"))
            .unwrap();
        assert!(near(quad_corners(&south.shape)[0], [7.0, -1.0, 18.0]));
        assert!(near(quad_corners(&south.shape)[3], [7.0, -1.0, 8.0]));
        for q in &quads {
            let Shape::Quad { face, .. } = &q.shape else {
                panic!("quad")
            };
            assert_eq!(face.cull, None);
            assert_eq!(q.material, opaque);
        }
        // The image region of a face is kept.
        let Shape::Quad { face, .. } = &south.shape else {
            panic!("quad")
        };
        assert_eq!(face.uv, [7.0, 6.0, 9.0, 16.0]);
        // No turn: the corners are the box's own, in the quad order.
        let flat = tilted_box(&part, [8.0, 0.0, 8.0], [1.0, 0.0, 0.0], 0.0);
        let up = flat
            .iter()
            .find(|q| matches!(&q.shape, Shape::Quad { face, .. } if face.image == "tex_up"))
            .unwrap();
        assert_eq!(
            quad_corners(&up.shape),
            [
                [7.0, 10.0, 7.0],
                [9.0, 10.0, 7.0],
                [9.0, 10.0, 9.0],
                [7.0, 10.0, 9.0]
            ]
        );
    }

    #[test]
    fn family_names_are_snake_case() {
        assert_eq!(Family::FenceGate.name(), "fence_gate");
        assert_eq!(Family::ButtonPlateLever.name(), "button_plate_lever");
        assert_eq!(Family::SnowLayer.name(), "snow_layer");
        assert_eq!(Family::Unknown.name(), "unknown");
        assert_eq!(Family::RedstoneGate.name(), "redstone_gate");
        for f in Family::ALL {
            assert_eq!(Family::from_name(f.name()), Some(f));
        }
        assert_eq!(Family::from_name("nope"), None);
    }

    #[test]
    fn registry_builds_once_per_state() {
        let mut reg = Registry::new();
        assert!(reg.is_empty());
        let a = BlockState::new("minecraft:a", vec![]);
        let a2 = BlockState::new(
            "minecraft:a",
            vec![("lit".to_string(), PropValue::Bool(true))],
        );
        let mut calls = 0;
        let mut build = |_: &BlockState| {
            calls += 1;
            (Family::Cube, Model::fallback())
        };
        let id1 = reg.model(&a, &mut build);
        let id2 = reg.model(&a, &mut build);
        let id3 = reg.model(&a2, |_| (Family::Air, Model::air()));
        assert_eq!(id1, id2);
        assert_ne!(id1, id3);
        assert_eq!(calls, 1);
        assert_eq!(reg.len(), 2);
        assert_eq!(reg.family(id1), Family::Cube);
        assert_eq!(reg.family(id3), Family::Air);
        assert!(reg.get(id1).fallback);
        assert!(reg.get(id3).parts.is_empty());
    }

    #[test]
    fn cell_combines_layers_once_per_pair() {
        let mut reg = Registry::new();
        let water = BlockState::new("minecraft:water", vec![]);
        let stone = BlockState::new("minecraft:stone", vec![]);
        let grass = BlockState::new("minecraft:grass", vec![]);
        let air = BlockState::new("minecraft:air", vec![]);
        let calls = std::cell::Cell::new(0);
        let mut build = |s: &BlockState| {
            calls.set(calls.get() + 1);
            match s.name.as_str() {
                "minecraft:water" => (
                    Family::Liquid,
                    Model::cube(faces(), Material::plain(Opacity::Blend)),
                ),
                "minecraft:stone" => (
                    Family::Cube,
                    Model::cube(faces(), Material::plain(Opacity::Opaque)),
                ),
                "minecraft:air" => (Family::Air, Model::air()),
                _ => (Family::CrossPlant, Model::fallback()),
            }
        };
        let one = reg.model(&stone, build);
        // Layer 1 None or air: the one-state id.
        assert_eq!(reg.cell(&stone, None, &mut build), one);
        assert_eq!(reg.cell(&stone, Some(&air), &mut build), one);
        assert_eq!(reg.len(), 1);

        // A pair: the parts of layer 0, then those of layer 1; the family is layer 0's.
        let pair = reg.cell(&stone, Some(&water), &mut build);
        assert_ne!(pair, one);
        assert_eq!(reg.family(pair), Family::Cube);
        let m = reg.get(pair);
        assert!(!m.fallback);
        assert_eq!(m.parts.len(), 2);
        assert_eq!(m.parts[0].material.opacity, Opacity::Opaque);
        assert_eq!(m.parts[1].material.opacity, Opacity::Blend);
        // The reverse order is another pair.
        let rev = reg.cell(&water, Some(&stone), &mut build);
        assert_ne!(rev, pair);
        assert_eq!(reg.get(rev).parts[0].material.opacity, Opacity::Blend);
        assert_eq!(reg.family(rev), Family::Liquid);

        // A fallback in either layer makes the pair a fallback.
        let a = reg.cell(&stone, Some(&grass), &mut build);
        let b = reg.cell(&grass, Some(&stone), &mut build);
        assert!(reg.get(a).fallback && reg.get(b).fallback);

        // The same pair again: the same id, nothing built, no new model.
        let before = (calls.get(), reg.len());
        assert_eq!(reg.cell(&stone, Some(&water), &mut build), pair);
        assert_eq!((calls.get(), reg.len()), before);
    }

    fn uv_of(part: &Part, face: Face) -> [f32; 4] {
        let Shape::Box { faces, .. } = &part.shape else {
            panic!("a box");
        };
        faces[face.index()].as_ref().unwrap().uv
    }

    #[test]
    fn placed_box_shows_the_matching_part_of_the_image() {
        let opaque = Material::plain(Opacity::Opaque);
        // A bottom slab: y 0 to 8, full in x and z.
        let slab = Part::boxed_placed([0.0; 3], [16.0, 8.0, 16.0], faces().map(Some), opaque);
        for face in [Face::North, Face::South, Face::East, Face::West] {
            assert_eq!(uv_of(&slab, face), [0.0, 8.0, 16.0, 16.0], "{face:?}");
        }
        assert_eq!(uv_of(&slab, Face::Up), [0.0, 0.0, 16.0, 16.0]);
        assert_eq!(uv_of(&slab, Face::Down), [0.0, 0.0, 16.0, 16.0]);

        // The high half of an east-rising stair: x 8 to 16, y 8 to 16, all of z.
        let high = Part::boxed_placed(
            [8.0, 8.0, 0.0],
            [16.0, 16.0, 16.0],
            faces().map(Some),
            opaque,
        );
        // South: u along +x, so the right half of the image; the top half of the rows.
        assert_eq!(uv_of(&high, Face::South), [8.0, 0.0, 16.0, 8.0]);
        // North: u along -x, so x 8..16 is the left half of the image.
        assert_eq!(uv_of(&high, Face::North), [0.0, 0.0, 8.0, 8.0]);
        // East: u along -z; West: u along +z; both span all of z.
        assert_eq!(uv_of(&high, Face::East), [0.0, 0.0, 16.0, 8.0]);
        assert_eq!(uv_of(&high, Face::West), [0.0, 0.0, 16.0, 8.0]);
        // Up: u along +x, v along +z. Down: u along -x.
        assert_eq!(uv_of(&high, Face::Up), [8.0, 0.0, 16.0, 16.0]);
        assert_eq!(uv_of(&high, Face::Down), [0.0, 0.0, 8.0, 16.0]);

        // A face that is not there stays not there.
        let mut some = faces().map(Some);
        some[Face::Down.index()] = None;
        let part = Part::boxed_placed([0.0; 3], [8.0; 3], some, opaque);
        let Shape::Box { faces, .. } = &part.shape else {
            panic!("a box");
        };
        assert!(faces[Face::Down.index()].is_none());
        assert_eq!(uv_of(&part, Face::West), [0.0, 8.0, 8.0, 16.0]);
    }

    fn water_state() -> BlockState {
        BlockState::new("minecraft:water", vec![])
    }

    #[test]
    fn registry_keys_by_context() {
        let mut reg = Registry::new();
        let stairs = BlockState::new("minecraft:oak_stairs", vec![]);
        let calls = std::cell::Cell::new(Vec::new());
        let build = |_: &BlockState, ctx: u32| {
            let mut v = calls.take();
            v.push(ctx);
            calls.set(v);
            (Family::Stairs, Model::fallback())
        };
        let none = reg.model_in(&stairs, 0, build);
        // Context 0 is the same id as the plain lookup, built only once.
        assert_eq!(reg.model(&stairs, |_| panic!("already built")), none);
        let one = reg.model_in(&stairs, 1, build);
        let two = reg.model_in(&stairs, 2, build);
        assert_eq!(reg.model_in(&stairs, 1, build), one);
        assert_eq!(reg.model_in(&stairs, 2, build), two);
        assert_eq!(reg.model_in(&stairs, 0, build), none);
        assert!(none != one && one != two && none != two);
        assert_eq!(calls.take(), vec![0, 1, 2]);
        assert_eq!(reg.len(), 3);
    }

    #[test]
    fn cell_in_uses_the_context_of_each_layer_and_builds_once() {
        let mut reg = Registry::new();
        let stone = BlockState::new("minecraft:stone", vec![]);
        let water = water_state();
        let calls = std::cell::Cell::new(0);
        let mut build = |s: &BlockState, ctx: u32| {
            calls.set(calls.get() + 1);
            // The context becomes the number of parts, so the models differ.
            let part = || {
                cube_part(
                    faces(),
                    Material::plain(if s.name.ends_with("water") {
                        Opacity::Blend
                    } else {
                        Opacity::Opaque
                    }),
                )
            };
            let family = if s.name.ends_with("water") {
                Family::Liquid
            } else {
                Family::Cube
            };
            (
                family,
                Model {
                    parts: (0..=ctx).map(|_| part()).collect(),
                    fallback: false,
                },
            )
        };
        let plain = reg.cell_in(&stone, Some(&water), Context::NONE, &mut build);
        assert_eq!(reg.get(plain).parts.len(), 2);
        assert_eq!(reg.cell(&stone, Some(&water), |_| panic!("built")), plain);
        // Layer 1 in context 1 is another model; layer 0 in context 0 stays the same one.
        let ctx = Context {
            layer0: 0,
            layer1: 1,
        };
        let raised = reg.cell_in(&stone, Some(&water), ctx, &mut build);
        assert_ne!(raised, plain);
        assert_eq!(reg.get(raised).parts.len(), 3);
        let before = (calls.get(), reg.len());
        assert_eq!(reg.cell_in(&stone, Some(&water), ctx, &mut build), raised);
        assert_eq!((calls.get(), reg.len()), before);
        // Context NONE gives today's ids.
        assert_eq!(
            reg.cell_in(&stone, Some(&water), Context::NONE, &mut build),
            plain
        );
        assert_eq!(Context::default(), Context::NONE);
    }

    #[test]
    fn a_liquid_in_both_layers_is_one_liquid_model() {
        let mut reg = Registry::new();
        let water = water_state();
        let bubbles = BlockState::new("minecraft:bubble_column", vec![]);
        let mut build = |_: &BlockState, _: u32| {
            (
                Family::Liquid,
                Model::cube(faces(), Material::plain(Opacity::Blend)),
            )
        };
        let alone = reg.model_in(&water, 0, build);
        let both = reg.cell_in(&water, Some(&water), Context::NONE, &mut build);
        assert_eq!(both, alone);
        assert_eq!(reg.get(both).parts.len(), 1);
        let column = reg.cell_in(&bubbles, Some(&water), Context::NONE, &mut build);
        assert_eq!(reg.get(column).parts.len(), 1);
        // A liquid under a non-liquid still combines.
        let stone = BlockState::new("minecraft:stone", vec![]);
        let mut cube = |s: &BlockState, _: u32| {
            if s.name.ends_with("water") {
                (Family::Liquid, Model::fallback())
            } else {
                (Family::Cube, Model::fallback())
            }
        };
        let id = reg.cell_in(&stone, Some(&water), Context::NONE, &mut cube);
        assert_eq!(reg.get(id).parts.len(), 2);
    }
}
