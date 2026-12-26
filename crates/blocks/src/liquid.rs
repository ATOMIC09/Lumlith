//! The shape of water and lava, the same for every edition: the level of a cell, the heights of
//! its four top corners from the cells around, and the box or sloped column that shows them.
//!
//! The edition crates say what each cell holds and pick the pictures.
//!
//! A "context" sums up the cells around a liquid: 0 when the surface is flat at the cell's own
//! height, [`FILLS_CELL`], or one byte per top corner (north-west, north-east, south-east,
//! south-west from the low byte up).

use crate::surface::liquid_flow;
use crate::{Face, Material, ModelFace, Part, Shape};

/// The context of a liquid that fills its cell because the same liquid is in the cell above.
pub const FILLS_CELL: u32 = 1;

/// The level of a liquid with this depth: 8 minus the depth for a depth of 0 (a source) to 7, 9
/// for any other (a falling liquid). An empty cell counts as level 0.
pub fn level(depth: i32) -> u32 {
    match depth {
        d @ 0..=7 => 8 - d as u32,
        _ => 9,
    }
}

/// The flat height in 1/16 block of a liquid with this depth (0 to 15): a falling liquid (8 to
/// 15) fills the cell; otherwise a source (0) is highest and depth 7 is lowest.
pub fn height(depth: i32) -> f32 {
    if depth >= 8 {
        16.0
    } else {
        16.0 * (8 - depth) as f32 / 9.0
    }
}

/// What one of the cells around holds, seen from one liquid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Around {
    /// The same liquid.
    Liquid {
        /// Its [`level`].
        level: u32,
        /// True when the same liquid lies on it.
        above: bool,
    },
    /// Nothing: it counts as the liquid at level 0.
    Empty,
    /// A solid block, the other liquid or anything else: ignored.
    Other,
}

/// The context of a liquid of level `own`; `above` says that the same liquid is in the cell
/// above, and `around(dx, dz)` what the cell at that offset on the same height holds (asked for
/// the eight cells around, and not at all when `above`).
///
/// Each corner byte is `(count - 1) << 6 | sum` of the levels of the `count` cells of this liquid
/// (empty cells included) around the corner, or 9 when one of them has it above (the corner is at
/// 16).
pub fn context(own: u32, above: bool, mut around: impl FnMut(i32, i32) -> Around) -> u32 {
    if above {
        return if own < 9 { FILLS_CELL } else { 0 };
    }
    // The level of the liquid in each of the 3 x 3 columns around the cell, and whether it has
    // the liquid above it, indexed [dz + 1][dx + 1].
    let mut levels = [[None::<(u32, bool)>; 3]; 3];
    levels[1][1] = Some((own, false));
    for dz in -1..=1i32 {
        for dx in -1..=1i32 {
            if (dx, dz) == (0, 0) {
                continue;
            }
            levels[(dz + 1) as usize][(dx + 1) as usize] = match around(dx, dz) {
                Around::Liquid { level, above } => Some((level, above)),
                Around::Empty => Some((0, false)),
                Around::Other => None,
            };
        }
    }
    let (mut context, mut flat) = (0u32, true);
    for (i, (sx, sz)) in [(-1, -1), (1, -1), (1, 1), (-1, 1)].into_iter().enumerate() {
        let cells = [(0, 0), (sx, 0), (0, sz), (sx, sz)]
            .map(|(dx, dz)| levels[(dz + 1) as usize][(dx + 1) as usize]);
        let (mut sum, mut count, mut raised) = (0u32, 0u32, false);
        for &(level, above) in cells.iter().flatten() {
            sum += level;
            count += 1;
            raised |= above;
        }
        let (byte, num, den) = if raised {
            (9, 9, 1)
        } else {
            (((count - 1) << 6) | sum, sum, count)
        };
        flat &= num == own * den;
        context |= byte << (8 * i);
    }
    if flat { 0 } else { context }
}

/// The corner heights (1/16 block) of a context with one byte per corner, made by [`context`].
pub fn corner_heights(context: u32) -> [f32; 4] {
    std::array::from_fn(|i| {
        let byte = (context >> (8 * i)) & 0xff;
        let (count, sum) = ((byte >> 6) + 1, byte & 0x3f);
        if sum == 9 && count == 1 {
            16.0
        } else {
            16.0 * sum as f32 / (9 * count) as f32
        }
    })
}

/// The part of a liquid of this depth in this context: a low box, or a sloped column.
///
/// `faces` are the pictures in [`Face::ALL`] order: the still one up and down, the flowing one on
/// the sides. Their `uv` and `cull` are set here; a sloped top takes the image of the north side.
pub fn part(context: u32, depth: i32, mut faces: [ModelFace; 6], material: Material) -> Part {
    if context != 0 && context != FILLS_CELL {
        for f in &mut faces {
            f.uv = [0.0, 0.0, 16.0, 16.0];
            f.cull = None;
        }
        let heights = corner_heights(context);
        let flow = liquid_flow(&heights);
        // A sloped top shows the flowing image, turned downhill.
        if flow.is_some() {
            faces[Face::Up.index()].image = faces[Face::North.index()].image.clone();
        }
        return Part {
            shape: Shape::Liquid {
                heights,
                flow,
                faces: faces.map(Some),
            },
            material,
        };
    }
    let height = if context == FILLS_CELL {
        16.0
    } else {
        height(depth)
    };
    for face in Face::ALL {
        let f = &mut faces[face.index()];
        f.cull = Some(face);
        f.uv = match face {
            Face::Up | Face::Down => [0.0, 0.0, 16.0, 16.0],
            _ => [0.0, 16.0 - height, 16.0, 16.0],
        };
    }
    // A surface below the top of the cell is never hidden by the block above.
    if height < 16.0 {
        faces[Face::Up.index()].cull = None;
    }
    Part::boxed([0.0; 3], [16.0, height, 16.0], faces.map(Some), material)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Opacity, Tint};

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    fn all_near(got: [f32; 4], want: [f32; 4]) -> bool {
        got.iter().zip(want).all(|(&g, w)| near(g, w))
    }

    fn liquid(depth: i32) -> Around {
        Around::Liquid {
            level: level(depth),
            above: false,
        }
    }

    fn covered(depth: i32) -> Around {
        Around::Liquid {
            level: level(depth),
            above: true,
        }
    }

    /// The context of a liquid of `depth` with the given cells around; the others are `fill`.
    fn filled(depth: i32, cells: &[((i32, i32), Around)], fill: Around) -> u32 {
        context(level(depth), false, |dx, dz| {
            cells
                .iter()
                .find(|(at, _)| *at == (dx, dz))
                .map_or(fill, |(_, c)| *c)
        })
    }

    /// Like [`filled`] with cells that are ignored around.
    fn among_solids(depth: i32, cells: &[((i32, i32), Around)]) -> u32 {
        filled(depth, cells, Around::Other)
    }

    fn corner_byte(context: u32, corner: usize) -> u32 {
        (context >> (8 * corner)) & 0xff
    }

    /// Six faces with a different image and tint each.
    fn pictures() -> [ModelFace; 6] {
        Face::ALL.map(|face| {
            let mut f = ModelFace::new(face.name());
            f.tint = Tint::Water;
            f
        })
    }

    fn flat_part(context: u32, depth: i32) -> ([f32; 3], [ModelFace; 6]) {
        let p = part(context, depth, pictures(), Material::plain(Opacity::Blend));
        let Shape::Box { min, max, faces } = p.shape else {
            panic!("expected a box");
        };
        assert_eq!(min, [0.0; 3]);
        (max, faces.map(Option::unwrap))
    }

    #[test]
    fn levels_and_flat_heights() {
        assert_eq!([0, 3, 7, 8, 15].map(level), [8, 5, 1, 9, 9]);
        assert!(near(height(0), 128.0 / 9.0));
        assert!(near(height(3), 80.0 / 9.0));
        assert!(near(height(7), 16.0 / 9.0));
        assert_eq!(height(8), 16.0);
        assert_eq!(height(15), 16.0);
    }

    #[test]
    fn a_liquid_under_the_same_liquid_fills_its_cell() {
        let never = |_: i32, _: i32| -> Around { panic!("no cell around is asked") };
        assert_eq!(context(level(0), true, never), FILLS_CELL);
        assert_eq!(context(level(7), true, never), FILLS_CELL);
        // A falling liquid is full already.
        assert_eq!(context(level(8), true, never), 0);
    }

    #[test]
    fn the_box_culls_and_shows_the_matching_part_of_the_sides() {
        let (max, faces) = flat_part(0, 3);
        let h = height(3);
        assert_eq!(max, [16.0, h, 16.0]);
        assert_eq!(faces[Face::Up.index()].cull, None);
        for face in [Face::Down, Face::North, Face::South, Face::East, Face::West] {
            assert_eq!(faces[face.index()].cull, Some(face), "{face:?}");
        }
        assert_eq!(faces[Face::Up.index()].uv, [0.0, 0.0, 16.0, 16.0]);
        assert_eq!(faces[Face::Down.index()].uv, [0.0, 0.0, 16.0, 16.0]);
        assert_eq!(faces[Face::North.index()].uv, [0.0, 16.0 - h, 16.0, 16.0]);
        for face in Face::ALL {
            assert_eq!(faces[face.index()].image, face.name());
        }
        // Falling, or under the same liquid: full height.
        for (ctx, depth) in [(0, 8), (FILLS_CELL, 3)] {
            let (max, faces) = flat_part(ctx, depth);
            assert_eq!(max, [16.0; 3]);
            assert_eq!(faces[Face::Up.index()].cull, Some(Face::Up));
            assert_eq!(faces[Face::East.index()].uv, [0.0, 0.0, 16.0, 16.0]);
        }
    }

    #[test]
    fn corners_take_the_mean_of_the_liquid_around_them() {
        // A source with depth 4 liquid to the east.
        let ctx = among_solids(0, &[((1, 0), liquid(4))]);
        // The west corners see only the source (level 8); the east corners the source and a
        // level 4: sum 12 of 2 cells.
        assert_eq!(corner_byte(ctx, 0), 8);
        assert_eq!(corner_byte(ctx, 1), (1 << 6) | 12);
        assert_eq!(corner_byte(ctx, 2), (1 << 6) | 12);
        assert_eq!(corner_byte(ctx, 3), 8);
        let heights = corner_heights(ctx);
        assert!(near(heights[0], 128.0 / 9.0) && near(heights[3], 128.0 / 9.0));
        assert!(near(heights[1], 96.0 / 9.0) && near(heights[2], 96.0 / 9.0));

        // The sloped column has the pictures and the material of the flat box.
        let material = Material::plain(Opacity::Blend);
        let p = part(ctx, 0, pictures(), material);
        let Shape::Liquid {
            heights: h,
            flow,
            faces,
        } = &p.shape
        else {
            panic!("expected a liquid");
        };
        assert_eq!(*h, heights);
        assert!(flow.is_some());
        assert_eq!(p.material, material);
        for face in Face::ALL {
            let f = faces[face.index()].as_ref().unwrap();
            // The top of a sloped column shows the flowing image of the sides.
            let image = if face == Face::Up {
                Face::North.name()
            } else {
                face.name()
            };
            assert_eq!((f.image.as_str(), f.tint), (image, Tint::Water));
            assert_eq!(f.uv, [0.0, 0.0, 16.0, 16.0]);
            assert_eq!(f.cull, None);
        }
    }

    #[test]
    fn a_corner_under_a_falling_liquid_is_at_the_top() {
        // Falling liquid to the east with the liquid above it: both east corners are 16.
        let ctx = among_solids(0, &[((1, 0), covered(8))]);
        assert_eq!(corner_byte(ctx, 0), 8);
        assert_eq!(corner_byte(ctx, 1), 9);
        assert_eq!(corner_byte(ctx, 2), 9);
        assert_eq!(corner_byte(ctx, 3), 8);
        let heights = corner_heights(ctx);
        assert_eq!(heights[1], 16.0);
        assert_eq!(heights[2], 16.0);
        assert!(near(heights[0], 128.0 / 9.0));
    }

    #[test]
    fn ignored_cells_leave_a_liquid_flat() {
        assert_eq!(among_solids(0, &[]), 0);
        // Equal neighbours keep it flat too.
        assert_eq!(among_solids(0, &[((1, 0), liquid(0))]), 0);
        // A depth 4 neighbour makes the east corners lower; the slope is not flat.
        assert_ne!(among_solids(0, &[((1, 0), liquid(4))]), 0);
        // Empty cells around the source lower the corners: not flat.
        assert_ne!(filled(0, &[], Around::Empty), 0);
    }

    #[test]
    fn empty_cells_count_as_level_zero() {
        // A source in the middle, depth 2 (level 6) to the east, falling liquid with the liquid
        // above it to the north, empty elsewhere.
        let mut cells = [
            ((1, 0), liquid(2)),
            ((0, -1), covered(8)),
            ((-1, 0), Around::Empty),
        ];
        let got = corner_heights(filled(0, &cells, Around::Empty));
        // Corners are NW, NE, SE, SW; heights are 16 * sum / (9 * count). The covered north cell
        // raises both north corners. SE: 8 + 6 + 0 + 0 over 4; SW: 8 + 0 + 0 + 0 over 4.
        let want = [16.0, 16.0, 16.0 * 14.0 / 36.0, 16.0 * 8.0 / 36.0];
        assert!(all_near(got, want), "{got:?} want {want:?}");
        // A solid cell to the west is ignored instead: SW sees only the source.
        cells[2].1 = Around::Other;
        let got = corner_heights(among_solids(0, &cells));
        let want = [16.0, 16.0, 16.0 * 14.0 / 18.0, 16.0 * 8.0 / 9.0];
        assert!(all_near(got, want), "{got:?} want {want:?}");
    }

    #[test]
    fn a_stream_slopes_and_its_corners_meet() {
        let stream = [0, 2, 4, 6];
        // The stream runs east between solid walls, with solid cells at both ends.
        let heights: Vec<[f32; 4]> = (0..4)
            .map(|i| {
                let mut cells = Vec::new();
                if i > 0 {
                    cells.push(((-1, 0), liquid(stream[i - 1])));
                }
                if i < 3 {
                    cells.push(((1, 0), liquid(stream[i + 1])));
                }
                corner_heights(among_solids(stream[i], &cells))
            })
            .collect();
        for pair in heights.windows(2) {
            // North-east meets north-west, south-east meets south-west.
            assert!(near(pair[0][1], pair[1][0]) && near(pair[0][2], pair[1][3]));
        }
        for h in &heights {
            assert!(h[0] > h[1] || h[0] == h[3] && h[0] >= h[1], "{h:?}");
        }
        assert!(heights[0][0] > heights[3][1], "{heights:?}");
    }

    #[test]
    fn corner_bytes_round_trip_to_heights() {
        // (count - 1) << 6 | sum is exact in ninths.
        for count in 1..=4u32 {
            for sum in count..=9 * count {
                if sum > 36 || (count == 1 && sum == 9) {
                    continue;
                }
                let byte = ((count - 1) << 6) | sum;
                let heights = corner_heights(byte | (byte << 8) | (byte << 16) | (byte << 24));
                let want = 16.0 * sum as f32 / (9 * count) as f32;
                assert!(heights.iter().all(|&h| near(h, want)), "{count} {sum}");
            }
        }
        assert_eq!(corner_heights(0x0909_0909), [16.0; 4]);
    }
}
