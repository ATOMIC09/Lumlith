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
    /// Light the part gives off; 0 for now.
    pub emission: f32,
    /// The fluid the part holds.
    pub medium: Medium,
}

impl Material {
    /// A material of `opacity` with no emission and no fluid.
    pub fn plain(opacity: Opacity) -> Material {
        Material {
            opacity,
            emission: 0.0,
            medium: Medium::None,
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

/// An axis-aligned box of a model; later tasks add other shapes.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// The low corner, in 1/16 block (0 to 16).
    pub min: [f32; 3],
    /// The high corner, in 1/16 block (0 to 16).
    pub max: [f32; 3],
    /// The faces in [`Face::ALL`] order; `None` means no face there.
    pub faces: [Option<ModelFace>; 6],
    /// What the box is made of.
    pub material: Material,
}

/// A full block from six faces (in [`Face::ALL`] order); each face is culled by its own direction.
pub fn cube_part(faces: [ModelFace; 6], material: Material) -> Part {
    let mut i = 0;
    let faces = faces.map(|mut f| {
        f.cull = Some(Face::ALL[i]);
        i += 1;
        Some(f)
    });
    Part {
        min: [0.0; 3],
        max: [16.0; 3],
        faces,
        material,
    }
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
    Special,
    Unknown,
}

impl Family {
    /// Every family, in declaration order.
    pub const ALL: [Family; 25] = [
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
            Family::Special => "special",
            Family::Unknown => "unknown",
        }
    }
}

/// The index of a model in a [`Registry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModelId(pub u32);

/// Every model built so far: one per distinct block state, and one per distinct cell pair.
#[derive(Debug, Default)]
pub struct Registry {
    models: Vec<(Family, Model)>,
    ids: HashMap<BlockState, ModelId>,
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
        self.ids.insert(state.clone(), id);
        id
    }

    /// The model id of a cell: layer 0 alone when layer 1 is `None` or air, else one model made
    /// of the parts of layer 0 followed by the parts of layer 1, built once per distinct pair.
    ///
    /// The combined model is a fallback when either layer's model is one; its family is layer 0's.
    pub fn cell(
        &mut self,
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        mut build: impl FnMut(&BlockState) -> (Family, Model),
    ) -> ModelId {
        let first = self.model(layer0, &mut build);
        let Some(layer1) = layer1.filter(|s| !s.is_air()) else {
            return first;
        };
        let second = self.model(layer1, &mut build);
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
        let id = ModelId(u32::try_from(self.models.len()).expect("fewer than 2^32 models"));
        self.models.push((family, combined));
        self.pairs.insert((first, second), id);
        id
    }

    /// The model with this id.
    pub fn get(&self, id: ModelId) -> &Model {
        &self.models[id.0 as usize].1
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
        assert_eq!(part.min, [0.0; 3]);
        assert_eq!(part.max, [16.0; 3]);
        for face in Face::ALL {
            let f = part.faces[face.index()].as_ref().unwrap();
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
        assert!(
            f.parts[0]
                .faces
                .iter()
                .all(|x| x.as_ref().is_some_and(|x| x.image.is_empty()))
        );
        let a = Model::air();
        assert!(a.parts.is_empty());
        assert!(!a.fallback);
    }

    #[test]
    fn family_names_are_snake_case() {
        assert_eq!(Family::FenceGate.name(), "fence_gate");
        assert_eq!(Family::ButtonPlateLever.name(), "button_plate_lever");
        assert_eq!(Family::SnowLayer.name(), "snow_layer");
        assert_eq!(Family::Unknown.name(), "unknown");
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
}
