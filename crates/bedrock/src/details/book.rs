//! The books of lecterns and enchanting tables, made of the parts the book image shows: two
//! covers (6 x 10), a spine (2 x 10), two blocks of pages (5 x 8 x 1) and a single page.
//!
//! Every side is a flat quad. A thin part is two quads a hair apart, so that each side shows its
//! own image.

use blocks::{Material, ModelFace, Opacity, Part};
use world::{BlockState, PropValue};

use super::{Detail, Sources};
use crate::models::spin;

/// The image of both books.
const IMAGE: &str = "textures/entity/enchanting_table_book";

/// The size of that image in texels.
const SIZE: (f32, f32) = (64.0, 32.0);

/// The distance of two sides that lie back to back, in 1/16 block.
const HAIR: f32 = 0.02;

/// How far the halves of an open book and the loose page rise, in degrees.
const HALF_LIFT: f32 = 5.0;
const PAGE_LIFT: f32 = 15.0;

/// The lectern's desk (see its block model): the y of its upper side before the tilt, the point
/// it is tilted about and the tilt in degrees.
const DESK_TOP: f32 = 13.6;
const DESK_PIVOT: [f32; 3] = [8.0, 11.6, 8.0];
const DESK_TILT: f32 = 22.5;

/// The middle of the book over an enchanting table, and how far it leans back in degrees. It is
/// high enough to clear the table and reaches into the cell above.
const HOVER: [f32; 3] = [8.0, 17.0, 8.0];
const LEAN: f32 = 45.0;

/// The corners of a quad in the order of [`Shape::Quad`].
type Corners = [[f32; 3]; 4];

/// A side of a part: its corners and the rectangle `x0 y0 x1 y1` of the image it shows.
type Sheet = (Corners, [f32; 4]);

/// `p` turned by `degrees` about the line along `axis` (0 is x, 1 is y, 2 is z) through the
/// origin, counted right-handed.
fn turned(p: [f32; 3], axis: usize, degrees: f32) -> [f32; 3] {
    let (s, c) = degrees.to_radians().sin_cos();
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut out = p;
    out[a] = p[a] * c - p[b] * s;
    out[b] = p[a] * s + p[b] * c;
    out
}

/// A level sheet from x `x0` to `x1` and z `-half` to `half`, its image seen from above (`up`)
/// or below, the top of the image towards -z.
fn level(x0: f32, x1: f32, y: f32, half: f32, up: bool, rect: [f32; 4]) -> Sheet {
    let (left, right) = if up { (x0, x1) } else { (x1, x0) };
    let corners = [
        [left, y, -half],
        [right, y, -half],
        [right, y, half],
        [left, y, half],
    ];
    (corners, rect)
}

/// The edges of a block of pages from x `x0` to `x1` and y `y0` to `y1`: the two sides along the
/// spine (at x0 with `low`, at x1 with `high`) and the two ends, cut from the unwrap at `u`.
fn edges(
    [x0, x1]: [f32; 2],
    [y0, y1]: [f32; 2],
    u: f32,
    low: bool,
    high: bool,
) -> impl Iterator<Item = Sheet> {
    let z = 4.0;
    let side = |x: f32, first: f32, second: f32, rect| {
        let corners = [
            [x, first, -z],
            [x, second, -z],
            [x, second, z],
            [x, first, z],
        ];
        (corners, rect)
    };
    let end = |z: f32, first: f32, second: f32, rect| {
        let corners = [
            [x0, first, z],
            [x1, first, z],
            [x1, second, z],
            [x0, second, z],
        ];
        (corners, rect)
    };
    [
        low.then(|| side(x0, y0, y1, [u, 11.0, u + 1.0, 19.0])),
        high.then(|| side(x1, y1, y0, [u + 6.0, 11.0, u + 7.0, 19.0])),
        Some(end(-z, y0, y1, [u + 1.0, 10.0, u + 6.0, 11.0])),
        Some(end(z, y1, y0, [u + 6.0, 10.0, u + 11.0, 11.0])),
    ]
    .into_iter()
    .flatten()
}

/// The sheet as a part, each corner put where `place` says.
fn part((corners, rect): Sheet, place: impl Fn([f32; 3]) -> [f32; 3]) -> Part {
    let mut face = ModelFace::new(IMAGE);
    let [x0, y0, x1, y1] = rect;
    face.uv = [
        x0 * 16.0 / SIZE.0,
        y0 * 16.0 / SIZE.1,
        x1 * 16.0 / SIZE.0,
        y1 * 16.0 / SIZE.1,
    ];
    Part::quad(corners.map(place), face, Material::plain(Opacity::Cutout))
}

/// The open book on the desk of a lectern whose reader stands on the south. The spine runs from
/// the reader away; the front cover is under the left half.
fn open() -> Vec<Part> {
    let desk = |p: [f32; 3]| {
        let at = [p[0] + 8.0, p[1] + DESK_TOP + HAIR, p[2] + 8.0];
        let from = std::array::from_fn(|k| at[k] - DESK_PIVOT[k]);
        let to = turned(from, 0, DESK_TILT);
        std::array::from_fn(|k| to[k] + DESK_PIVOT[k])
    };
    // The spine lies flat under the two halves.
    let mut parts = vec![
        part(
            level(-1.0, 1.0, -HAIR, 5.0, false, [12.0, 0.0, 14.0, 10.0]),
            desk,
        ),
        part(
            level(-1.0, 1.0, 0.0, 5.0, true, [14.0, 0.0, 16.0, 10.0]),
            desk,
        ),
    ];
    // The right half, then the left: the outer and inner image of its cover and where the
    // unwrap of its pages starts.
    for (right, outer, inner, pages) in [(true, 0.0, 6.0, 0.0), (false, 16.0, 22.0, 12.0)] {
        let (x0, x1) = if right { (0.0, 6.0) } else { (-6.0, 0.0) };
        let block = if right { [0.0, 5.0] } else { [-5.0, 0.0] };
        let lift = if right { HALF_LIFT } else { -HALF_LIFT };
        let place = |p: [f32; 3]| desk(turned(p, 2, lift));
        let height = [2.0 * HAIR, 1.0];
        let sheets = [
            level(x0, x1, HAIR, 5.0, false, [outer, 0.0, outer + 6.0, 10.0]),
            level(
                x0,
                x1,
                2.0 * HAIR,
                5.0,
                true,
                [inner, 0.0, inner + 6.0, 10.0],
            ),
            level(
                block[0],
                block[1],
                height[1],
                4.0,
                true,
                [pages + 1.0, 11.0, pages + 6.0, 19.0],
            ),
        ];
        let sides = edges(block, height, pages, !right, right);
        parts.extend(sheets.into_iter().chain(sides).map(|s| part(s, place)));
    }
    // One page on its way over, hinged in the middle.
    let place = |p: [f32; 3]| {
        let risen = turned(p, 2, PAGE_LIFT);
        desk([risen[0], risen[1] + 1.0 + HAIR, risen[2]])
    };
    parts.push(part(
        level(0.0, 5.0, HAIR, 4.0, true, [24.0, 10.0, 29.0, 18.0]),
        place,
    ));
    parts.push(part(
        level(0.0, 5.0, 0.0, 4.0, false, [29.0, 10.0, 34.0, 18.0]),
        place,
    ));
    parts
}

/// The closed book over an enchanting table, its front cover towards the direction `turn`
/// (radians from +x towards +z) and leaning back.
fn closed(turn: f32) -> Vec<Part> {
    // Built lying flat: front cover up, spine at -x, top of the image towards -z. Then stood
    // up, leant back and turned.
    let place = |p: [f32; 3]| {
        let leant = turned(turned(p, 0, 90.0), 0, -LEAN);
        let at = turned(leant, 1, 90.0 - turn.to_degrees());
        std::array::from_fn(|k| at[k] + HOVER[k])
    };
    let spine = (
        [
            [-3.0, -1.0, -5.0],
            [-3.0, 1.0, -5.0],
            [-3.0, 1.0, 5.0],
            [-3.0, -1.0, 5.0],
        ],
        [12.0, 0.0, 14.0, 10.0],
    );
    let mut sheets = vec![
        level(-3.0, 3.0, 1.0, 5.0, true, [16.0, 0.0, 22.0, 10.0]),
        level(-3.0, 3.0, 1.0 - HAIR, 5.0, false, [22.0, 0.0, 28.0, 10.0]),
        level(-3.0, 3.0, -1.0, 5.0, false, [0.0, 0.0, 6.0, 10.0]),
        level(-3.0, 3.0, -1.0 + HAIR, 5.0, true, [6.0, 0.0, 12.0, 10.0]),
        spine,
    ];
    let (inner, middle) = (1.0 - 2.0 * HAIR, 0.0);
    sheets.extend(edges([-3.0, 2.0], [middle, inner], 0.0, false, true));
    sheets.extend(edges([-3.0, 2.0], [-inner, middle], 12.0, false, true));
    sheets.into_iter().map(|s| part(s, place)).collect()
}

/// The book on the lectern at `cell`; `None` when the packs lack its image.
pub(super) fn lectern(cell: [i32; 3], state: &BlockState, sources: &Sources<'_>) -> Option<Detail> {
    let reader = state.properties.iter().find_map(|(n, v)| match v {
        PropValue::Str(v) if n == "minecraft:cardinal_direction" => Some(v.as_str()),
        _ => None,
    });
    // Quarter turns clockwise from the south, in sixteenths.
    let turn = match reader {
        Some("south") => 0,
        Some("west") => 4,
        Some("east") => 12,
        _ => 8,
    };
    (sources.has_image)(IMAGE).then(|| Detail {
        cell,
        replace: false,
        parts: spin(open(), turn).parts,
    })
}

/// The book over the enchanting table at `cell`; `None` when the packs lack its image.
pub(super) fn table(cell: [i32; 3], turn: f32, sources: &Sources<'_>) -> Option<Detail> {
    (sources.has_image)(IMAGE).then(|| Detail {
        cell,
        replace: false,
        parts: closed(if turn.is_finite() { turn } else { 0.0 }),
    })
}

#[cfg(test)]
mod tests {
    use blocks::Shape;

    use super::*;

    /// The corners of a part that is a quad.
    fn corners(part: &Part) -> Corners {
        match &part.shape {
            Shape::Quad { corners, .. } => *corners,
            _ => panic!("expected a quad"),
        }
    }

    /// The lowest and highest value of the parts on each axis.
    fn bounds(parts: &[Part]) -> ([f32; 3], [f32; 3]) {
        let all = || parts.iter().flat_map(corners);
        (
            std::array::from_fn(|k| all().map(|c| c[k]).fold(f32::MAX, f32::min)),
            std::array::from_fn(|k| all().map(|c| c[k]).fold(f32::MIN, f32::max)),
        )
    }

    #[test]
    fn the_open_book_lies_on_the_desk_and_rises_away_from_the_reader() {
        let parts = open();
        let (low, high) = bounds(&parts);
        // Centred, within the desk, reaching at most into the cell above.
        assert!((low[0] + high[0] - 16.0).abs() < 1.0, "{low:?} {high:?}");
        assert!(low[0] > 0.0 && high[0] < 16.0 && low[2] > 0.0 && high[2] < 16.0);
        assert!(low[1] > 8.0 && high[1] < 32.0);
        // The first sheet is the spine: its far end (first corner) is the higher one.
        let spine = corners(&parts[0]);
        assert!(spine[0][2] < spine[3][2] && spine[0][1] > spine[3][1]);
    }

    #[test]
    fn the_closed_book_hovers_over_the_table_and_turns() {
        for turn in [0.0, 1.0, -2.5] {
            let (low, high) = bounds(&closed(turn));
            assert!(low[1] > 12.0 && high[1] < 32.0, "{low:?} {high:?}");
            assert!(low[0] > 0.0 && high[0] < 16.0 && low[2] > 0.0 && high[2] < 16.0);
        }
        // The first sheet is the front cover: it looks the way the turn says, and up.
        let normal = |turn: f32| {
            let [a, b, _, d] = corners(&closed(turn)[0]);
            let u: [f32; 3] = std::array::from_fn(|k| b[k] - a[k]);
            let v: [f32; 3] = std::array::from_fn(|k| d[k] - a[k]);
            [
                v[1] * u[2] - v[2] * u[1],
                v[2] * u[0] - v[0] * u[2],
                v[0] * u[1] - v[1] * u[0],
            ]
        };
        let east = normal(0.0);
        assert!(
            east[0] > 0.0 && east[1] > 0.0 && east[2].abs() < 1e-3,
            "{east:?}"
        );
        let south = normal(std::f32::consts::FRAC_PI_2);
        assert!(
            south[2] > 0.0 && south[1] > 0.0 && south[0].abs() < 1e-3,
            "{south:?}"
        );
    }
}
