//! Edition-neutral block data: which textures a block uses on each of its faces, and the models
//! and materials built from them.
//!
//! The readers that fill these types live in the edition crates.

pub mod atlas;
pub mod glint;
pub mod image;
pub mod light;
pub mod liquid;
mod model;
pub mod nudge;
pub mod sheet;
pub mod surface;

pub use model::{
    Context, Family, Material, Medium, Model, ModelFace, ModelId, Opacity, Part, Registry, Shape,
    Tint, crop, cross, cube_part, model_of, tilted_box,
};

/// One of the six faces of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    /// The top face (+y).
    Up,
    /// The bottom face (-y).
    Down,
    /// The face towards -z.
    North,
    /// The face towards +z.
    South,
    /// The face towards +x.
    East,
    /// The face towards -x.
    West,
}

impl Face {
    /// Every face, in the order used to index per-face arrays.
    pub const ALL: [Face; 6] = [
        Face::Up,
        Face::Down,
        Face::North,
        Face::South,
        Face::East,
        Face::West,
    ];

    /// The position of this face in [`Face::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// The lowercase name of the face (`up`, `north`, ...).
    pub fn name(self) -> &'static str {
        match self {
            Face::Up => "up",
            Face::Down => "down",
            Face::North => "north",
            Face::South => "south",
            Face::East => "east",
            Face::West => "west",
        }
    }
}

/// An 8-bit RGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub [u8; 3]);

impl Rgb {
    /// Parses `#rrggbb` (hex digits of either case); anything else is `None`.
    pub fn from_hex(text: &str) -> Option<Rgb> {
        let digits = text.strip_prefix('#')?.as_bytes();
        if digits.len() != 6 || !digits.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        let pair = |i: usize| {
            let s = std::str::from_utf8(&digits[i..i + 2]).ok()?;
            u8::from_str_radix(s, 16).ok()
        };
        Some(Rgb([pair(0)?, pair(2)?, pair(4)?]))
    }
}

/// One image a face can show, with its optional colours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureVariant {
    /// The key of the image file in the packs (for example `textures/blocks/stone`).
    pub image: String,
    /// The overlay colour, if the entry has one.
    pub overlay: Option<Rgb>,
    /// The tint colour, if the entry has one.
    pub tint: Option<Rgb>,
}

/// The texture of one face.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceTexture {
    /// The texture key the face names (a key of the terrain table).
    pub terrain_key: String,
    /// The variants of the key, in list order; a family rule picks one later.
    pub variants: Vec<TextureVariant>,
    /// True when the image looks the same whatever its rotation.
    pub isotropic: bool,
}

/// The textures of a block on its six faces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockTextures {
    /// One texture per face, in [`Face::ALL`] order.
    pub faces: [FaceTexture; 6],
}

impl BlockTextures {
    /// The texture of `face`.
    pub fn face(&self, face: Face) -> &FaceTexture {
        &self.faces[face.index()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn face_order_and_names() {
        for (i, face) in Face::ALL.into_iter().enumerate() {
            assert_eq!(face.index(), i);
        }
        let names: Vec<&str> = Face::ALL.iter().map(|f| f.name()).collect();
        assert_eq!(names, ["up", "down", "north", "south", "east", "west"]);
    }

    #[test]
    fn hex_colours() {
        assert_eq!(Rgb::from_hex("#79c05a"), Some(Rgb([0x79, 0xc0, 0x5a])));
        assert_eq!(Rgb::from_hex("#FFAA00"), Some(Rgb([255, 170, 0])));
        for bad in ["", "#", "79c05a", "#79c05", "#79c05a0", "#79c05g", "#é9c05"] {
            assert_eq!(Rgb::from_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn face_lookup() {
        let face = |key: &str| FaceTexture {
            terrain_key: key.to_string(),
            variants: Vec::new(),
            isotropic: false,
        };
        let textures = BlockTextures {
            faces: Face::ALL.map(|f| face(f.name())),
        };
        for f in Face::ALL {
            assert_eq!(textures.face(f).terrain_key, f.name());
        }
    }
}
