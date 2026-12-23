//! Big and small dripleaves. Their images are not listed by the game's block entries, so they are
//! named here.
//!
//! Both are built with their front to the north and turned to `minecraft:cardinal_direction`.
//! The stem of a big dripleaf stands behind the middle of the cell; its head is a leaf that
//! tilts down about its back edge.

use blocks::{Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::{bool_property, facing_model, str_property};

const BIG_STEM: &str = "textures/blocks/big_dripleaf_stem";
const BIG_TOP: &str = "textures/blocks/big_dripleaf_top";
/// The hanging long edges.
const BIG_EDGE: &str = "textures/blocks/big_dripleaf_side1";
/// The hanging front edge.
const BIG_TIP: &str = "textures/blocks/big_dripleaf_side2";
const SMALL_STEM_LOWER: &str = "textures/blocks/small_dripleaf_stem_bottom";
const SMALL_STEM_UPPER: &str = "textures/blocks/small_dripleaf_stem_top";
const SMALL_TOP: &str = "textures/blocks/small_dripleaf_top";
const SMALL_SIDE: &str = "textures/blocks/small_dripleaf_side";

/// The height of the big leaf.
const LEAF: f32 = 15.0;

/// A cut-out quad showing `uv` of `image`; `plant` lights it as if it faced up.
fn quad(image: &str, uv: [f32; 4], corners: [[f32; 3]; 4], plant: bool) -> Part {
    let mut face = ModelFace::new(image);
    face.uv = uv;
    let material = Material {
        shade_up: plant,
        ..Material::plain(Opacity::Cutout)
    };
    Part::quad(corners, face, material)
}

/// An upright quad from `a` to `b` (x, z), from `top` down to `bottom`.
fn upright(
    image: &str,
    uv: [f32; 4],
    [a, b]: [[f32; 2]; 2],
    [top, bottom]: [f32; 2],
    plant: bool,
) -> Part {
    let corners = [
        [a[0], top, a[1]],
        [b[0], top, b[1]],
        [b[0], bottom, b[1]],
        [a[0], bottom, a[1]],
    ];
    quad(image, uv, corners, plant)
}

/// Turns the point down about the back edge of the leaf (the line along x at y [`LEAF`], z 16)
/// by `angle` radians. The low back corners of the long edges would swing out behind the cell,
/// so they stay on its side.
fn tilt([x, y, z]: [f32; 3], angle: f32) -> [f32; 3] {
    let (s, c) = angle.sin_cos();
    let (dy, dz) = (y - LEAF, z - 16.0);
    [
        x,
        LEAF + dz * s + dy * c,
        (16.0 + dz * c - dy * s).min(16.0),
    ]
}

/// The model of a big dripleaf: its stem, and in the top cell its leaf.
pub(super) fn big(state: &BlockState) -> Option<Model> {
    let head = bool_property(state, "big_dripleaf_head");
    let height = if head { LEAF } else { 16.0 };
    // Two planes across each other, 4 behind the middle, as wide as the painted stem.
    let stem_uv = [2.0, 16.0 - height, 14.0, 16.0];
    let mut parts: Vec<Part> = [[[4.0, 8.0], [12.0, 16.0]], [[4.0, 16.0], [12.0, 8.0]]]
        .into_iter()
        .map(|ends| upright(BIG_STEM, stem_uv, ends, [height, 0.0], true))
        .collect();
    if head {
        let angle = match str_property(state, "big_dripleaf_tilt") {
            Some("partial_tilt") => 22.5_f32.to_radians(),
            Some("full_tilt") => 45.0_f32.to_radians(),
            _ => 0.0,
        };
        // Seen from above with the image top at the back and its tip at the front.
        let top = quad(
            BIG_TOP,
            [0.0, 0.0, 16.0, 16.0],
            [
                [16.0, LEAF, 16.0],
                [0.0, LEAF, 16.0],
                [0.0, LEAF, 0.0],
                [16.0, LEAF, 0.0],
            ],
            false,
        );
        let edge_uv = [0.0, 0.0, 16.0, 4.0];
        let drop = [LEAF, LEAF - 4.0];
        let mut leaf = vec![
            top,
            upright(BIG_TIP, edge_uv, [[16.0, 0.0], [0.0, 0.0]], drop, false),
            upright(BIG_EDGE, edge_uv, [[0.0, 16.0], [0.0, 0.0]], drop, false),
            upright(BIG_EDGE, edge_uv, [[16.0, 16.0], [16.0, 0.0]], drop, false),
        ];
        for part in &mut leaf {
            if let blocks::Shape::Quad { corners, .. } = &mut part.shape {
                *corners = corners.map(|p| tilt(p, angle));
            }
        }
        parts.extend(leaf);
    }
    facing_model(parts, state)
}

/// Where the three small leaves stand: the low corner of their quarter (x, z) and their height.
const LEAVES: [([f32; 2], f32); 3] = [([0.0, 0.0], 3.0), ([8.0, 0.0], 8.0), ([8.0, 8.0], 12.0)];

/// The model of a half of a small dripleaf: its stem, and in the upper half three leaves.
pub(super) fn small(state: &BlockState) -> Option<Model> {
    let upper = bool_property(state, "upper_block_bit");
    let stem = if upper {
        SMALL_STEM_UPPER
    } else {
        SMALL_STEM_LOWER
    };
    let whole = [0.0, 0.0, 16.0, 16.0];
    let mut parts: Vec<Part> = [[[0.8, 0.8], [15.2, 15.2]], [[0.8, 15.2], [15.2, 0.8]]]
        .into_iter()
        .map(|ends| upright(stem, whole, ends, [16.0, 0.0], true))
        .collect();
    if upper {
        for ([x, z], y) in LEAVES {
            let (x1, z1) = (x + 8.0, z + 8.0);
            let corners = [[x, y, z], [x1, y, z], [x1, y, z1], [x, y, z1]];
            parts.push(quad(SMALL_TOP, [0.0, 0.0, 8.0, 8.0], corners, false));
            for ends in [
                [[x, z], [x1, z]],
                [[x1, z], [x1, z1]],
                [[x1, z1], [x, z1]],
                [[x, z1], [x, z]],
            ] {
                let uv = [0.0, 0.0, 8.0, 1.0];
                parts.push(upright(SMALL_SIDE, uv, ends, [y, y - 1.0], false));
            }
        }
    }
    facing_model(parts, state)
}

#[cfg(test)]
mod tests {
    use blocks::Face;
    use world::PropValue;

    use super::super::test_support::{bounds, image_of, state};
    use super::*;

    const DIRECTIONS: [&str; 4] = ["north", "east", "south", "west"];

    fn text(s: &str) -> PropValue {
        PropValue::Str(s.to_string())
    }

    fn inside(model: &Model) {
        assert!(!model.fallback);
        for part in &model.parts {
            let (min, max) = bounds(part);
            assert!(min.iter().all(|v| *v >= -0.001), "{min:?}");
            assert!(max.iter().all(|v| *v <= 16.001), "{max:?}");
        }
    }

    fn leaf(direction: &str, tilt: &str, head: bool) -> Model {
        let state = state(
            "big_dripleaf",
            &[
                ("big_dripleaf_head", PropValue::Bool(head)),
                ("big_dripleaf_tilt", text(tilt)),
                ("minecraft:cardinal_direction", text(direction)),
            ],
        );
        big(&state).unwrap()
    }

    #[test]
    fn every_big_state_stays_inside_its_cell() {
        for direction in DIRECTIONS {
            for tilt in ["none", "unstable", "partial_tilt", "full_tilt"] {
                let head = leaf(direction, tilt, true);
                inside(&head);
                assert_eq!(head.parts.len(), 6);
                assert_eq!(image_of(&head.parts[2], Face::Up), BIG_TOP);
                let stem = leaf(direction, tilt, false);
                inside(&stem);
                assert_eq!(stem.parts.len(), 2);
                assert_eq!(bounds(&stem.parts[0]).1[1], 16.0);
                assert_eq!(bounds(&head.parts[0]).1[1], 15.0);
            }
        }
    }

    #[test]
    fn the_leaf_turns_with_the_direction_and_tilts_at_its_front() {
        // The front edge of the flat leaf, and the middle of the stem, for each direction.
        for (direction, axis, edge, stem) in [
            ("north", 2, 0.0, 12.0),
            ("south", 2, 16.0, 4.0),
            ("west", 0, 0.0, 12.0),
            ("east", 0, 16.0, 4.0),
        ] {
            let model = leaf(direction, "none", true);
            let (min, max) = bounds(&model.parts[3]);
            assert!((min[axis] - edge).abs() < 0.01 && (max[axis] - edge).abs() < 0.01);
            let (min, max) = bounds(&model.parts[0]);
            assert!(((min[axis] + max[axis]) / 2.0 - stem).abs() < 0.01);
        }
        for (tilt, low) in [("partial_tilt", 8.877), ("full_tilt", 3.686)] {
            let model = leaf("north", tilt, true);
            assert!((bounds(&model.parts[2]).0[1] - low).abs() < 0.01, "{tilt}");
        }
    }

    #[test]
    fn a_small_dripleaf_has_leaves_in_its_upper_half() {
        for direction in DIRECTIONS {
            for upper in [false, true] {
                let state = state(
                    "small_dripleaf_block",
                    &[
                        ("upper_block_bit", PropValue::Bool(upper)),
                        ("minecraft:cardinal_direction", text(direction)),
                    ],
                );
                let model = small(&state).unwrap();
                inside(&model);
                assert_eq!(model.parts.len(), if upper { 17 } else { 2 });
                let stem = if upper {
                    SMALL_STEM_UPPER
                } else {
                    SMALL_STEM_LOWER
                };
                assert_eq!(image_of(&model.parts[0], Face::Up), stem);
            }
        }
    }
}
