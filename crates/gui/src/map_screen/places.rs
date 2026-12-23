//! Small calculations of the map's screen: the wheel, the first view and places.

use eframe::egui::{Event, MouseWheelUnit, Rect, pos2};
use map::MapLevel;
use project::SceneBox;
use world::ChunkPos;

use crate::render_box::BlockRect;
use crate::view::MapView;

/// Points of wheel movement that make one level.
const POINTS_PER_LEVEL: f64 = 50.0;

/// The corners of a box as a script's line has them.
pub(super) fn box_text(held: SceneBox) -> String {
    let ([x0, y0, z0], [x1, y1, z1]) = (held.min, held.max);
    format!("{x0} {y0} {z0} {x1} {y1} {z1}")
}

/// A block area as `[x0, z0, x1, z1]`.
pub(super) fn blocks(area: BlockRect) -> [i32; 4] {
    [area.min[0], area.min[1], area.max[0], area.max[1]]
}

/// The place in points of `[left, top, right, bottom]` in pixels of the map, which begins at
/// the screen pixel `corner`.
pub fn points(r: [f64; 4], corner: [f32; 2], ppp: f32) -> Rect {
    let point = |x: f64, y: f64| pos2((corner[0] + x as f32) / ppp, (corner[1] + y as f32) / ppp);
    Rect::from_min_max(point(r[0], r[1]), point(r[2], r[3]))
}

/// The whole levels the wheel and pinch events make; `sum` keeps what is left over.
pub fn wheel_levels(sum: &mut f64, events: &[Event]) -> i32 {
    for event in events {
        *sum += match event {
            Event::MouseWheel { unit, delta, .. } => match unit {
                MouseWheelUnit::Point => f64::from(delta.y) / POINTS_PER_LEVEL,
                MouseWheelUnit::Line | MouseWheelUnit::Page => f64::from(delta.y),
            },
            Event::Zoom(factor) if *factor > 0.0 => f64::from(*factor).log2(),
            _ => 0.0,
        };
    }
    let whole = sum.trunc();
    *sum -= whole;
    whole as i32
}

/// The whole physical pixels of `area`: the left top one and how many across and down.
pub fn pixel_area(area: Rect, ppp: f32) -> ([f32; 2], [u32; 2]) {
    let corner = [(area.left() * ppp).ceil(), (area.top() * ppp).ceil()];
    let size = [
        (area.right() * ppp - corner[0]).floor().max(0.0) as u32,
        (area.bottom() * ppp - corner[1]).floor().max(0.0) as u32,
    ];
    (corner, size)
}

/// The view a world is shown with: as it was left, or else around its spawn point.
pub(super) fn first_view(
    resume: Option<(MapLevel, [f64; 2])>,
    spawn: Option<[i32; 2]>,
    bounds: [i32; 4],
    chunks: &[ChunkPos],
    size: [u32; 2],
) -> MapView {
    if let Some((level, centre)) = resume {
        let mut view = MapView::new(level, [0; 2], size);
        view.centre_on(centre);
        return view;
    }
    let level = MapLevel::ALL[4];
    let centre = opening_centre(spawn, bounds, chunks, level, size);
    MapView::new(level, centre, size)
}

/// The block in the middle of a world that is first shown.
pub(super) fn opening_centre(
    spawn: Option<[i32; 2]>,
    bounds: [i32; 4],
    chunks: &[ChunkPos],
    level: MapLevel,
    size: [u32; 2],
) -> [i32; 2] {
    let middle = [0, 1].map(|i| ((i64::from(bounds[i]) + i64::from(bounds[i + 2])) / 2) as i32);
    let centre = spawn.unwrap_or(middle);
    let area = MapView::new(level, centre, size).area();
    unseen_target(chunks, area, centre).unwrap_or(centre)
}

/// The middle of the chunk nearest to `centre`, if no chunk lies in the block area.
pub(super) fn unseen_target(
    chunks: &[ChunkPos],
    area: [i32; 4],
    centre: [i32; 2],
) -> Option<[i32; 2]> {
    let [x0, z0, x1, z1] = area;
    let seen = |c: &ChunkPos| {
        let (x, z) = (c.x * 16, c.z * 16);
        x < x1 && x + 16 > x0 && z < z1 && z + 16 > z0
    };
    if chunks.iter().any(seen) {
        return None;
    }
    let distance = |c: &&ChunkPos| {
        let x = i64::from(c.x) * 16 + 8 - i64::from(centre[0]);
        let z = i64::from(c.z) * 16 + 8 - i64::from(centre[1]);
        i128::from(x).pow(2) + i128::from(z).pow(2)
    };
    let nearest = chunks.iter().min_by_key(distance);
    nearest.map(|c| [c.x * 16 + 8, c.z * 16 + 8])
}

/// The finished share of the missing regions.
pub(super) fn share(missing: Option<usize>, peak: usize) -> f32 {
    match missing {
        Some(missing) if peak > 0 => 1.0 - missing as f32 / peak as f32,
        _ => 0.0,
    }
}
