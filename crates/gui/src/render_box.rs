//! The render box: its arithmetic in blocks, its parts on the screen and how it is changed.
//! x goes to the east and z to the south; places on the screen are points.

use std::collections::HashMap;

use eframe::egui::{CursorIcon, Pos2, Rect, Vec2, pos2, vec2};
use project::{NO_TOP, SceneBox};
use world::{Dimension, RegionPos};

use crate::shelf::RegionHeights;

/// The longest side of a box, in blocks.
pub const MOST: i32 = 2048;
/// Points the pointer has to go for a press to draw a box.
const LEAST_DRAG: f32 = 4.0;
/// Points from a corner that still take hold of it.
const CORNER_REACH: f32 = 10.0;
/// Points from the line that still take hold of it.
const LINE_REACH: f32 = 6.0;
/// The shortest side on the screen that has a handle in its middle.
const SIDE_HANDLE_FROM: f32 = 60.0;
/// The least visible side of a box that has the grip inside.
const GRIP_INSIDE_FROM: f32 = 72.0;
/// How far from the box a grip outside has its middle.
const GRIP_OUT: f32 = 22.0;
/// The side of the grip's plate.
pub const GRIP: f32 = 28.0;
/// Blocks along a side of a region, and of a cell of its floors.
const REGION: i32 = 512;
const CELL: i32 = 8;
/// Blocks a bottom that follows the map lies below the lowest floor.
const UNDER_FLOOR: i32 = 4;
/// Points between a size plate and the line.
const LABEL_GAP: f32 = 10.0;

/// An area of whole blocks `[x, z]`; `max` is outside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockRect {
    /// The north west corner.
    pub min: [i32; 2],
    /// The south east corner.
    pub max: [i32; 2],
}

impl BlockRect {
    /// The sides along x and z.
    pub fn size(&self) -> [i32; 2] {
        [0, 1].map(|i| self.max[i] - self.min[i])
    }
}

/// The box from the block pressed on to the block under the pointer, both inside.
pub fn drawn(from: [i32; 2], to: [i32; 2]) -> BlockRect {
    let axis = |i: usize| {
        let (from, to) = (from[i], to[i]);
        if to >= from {
            (from, to.saturating_add(1).min(from.saturating_add(MOST)))
        } else {
            let max = from.saturating_add(1);
            (to.max(max.saturating_sub(MOST)), max)
        }
    };
    let (x, z) = (axis(0), axis(1));
    BlockRect {
        min: [x.0, z.0],
        max: [x.1, z.1],
    }
}

/// `rect` with the edges of `part` at the block borders nearest to the point `to`.
pub fn resized(mut rect: BlockRect, part: Part, to: [f64; 2]) -> BlockRect {
    for (i, end) in part.ends().into_iter().enumerate() {
        let border = to[i].round() as i32;
        if end < 0 {
            let max = rect.max[i];
            rect.min[i] = border.clamp(max.saturating_sub(MOST), max.saturating_sub(1));
        } else if end > 0 {
            let min = rect.min[i];
            rect.max[i] = border.clamp(min.saturating_add(1), min.saturating_add(MOST));
        }
    }
    rect
}

/// `rect` moved by whole blocks.
pub fn moved(rect: BlockRect, by: [i32; 2]) -> BlockRect {
    let add = |at: [i32; 2]| [0, 1].map(|i| at[i].saturating_add(by[i]));
    BlockRect {
        min: add(rect.min),
        max: add(rect.max),
    }
}

/// What of a box the pointer can take hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// The corner at the low x and z.
    NorthWest,
    /// The side at the low z.
    North,
    /// The corner at the high x and low z.
    NorthEast,
    /// The side at the high x.
    East,
    /// The corner at the high x and z.
    SouthEast,
    /// The side at the high z.
    South,
    /// The corner at the low x and high z.
    SouthWest,
    /// The side at the low x.
    West,
    /// The grip that moves the box.
    Grip,
}

impl Part {
    const CORNERS: [Part; 4] = [
        Part::NorthWest,
        Part::NorthEast,
        Part::SouthEast,
        Part::SouthWest,
    ];
    const SIDES: [Part; 4] = [Part::North, Part::East, Part::South, Part::West];

    /// Which edge it changes along x and z: -1 the low one, 1 the high one, 0 none.
    fn ends(self) -> [i8; 2] {
        match self {
            Part::NorthWest => [-1, -1],
            Part::North => [0, -1],
            Part::NorthEast => [1, -1],
            Part::East => [1, 0],
            Part::SouthEast => [1, 1],
            Part::South => [0, 1],
            Part::SouthWest => [-1, 1],
            Part::West => [-1, 0],
            Part::Grip => [0, 0],
        }
    }

    /// The pointer over the part.
    pub fn cursor(self) -> CursorIcon {
        match self {
            Part::NorthWest | Part::SouthEast => CursorIcon::ResizeNwSe,
            Part::NorthEast | Part::SouthWest => CursorIcon::ResizeNeSw,
            Part::East | Part::West => CursorIcon::ResizeHorizontal,
            Part::North | Part::South => CursorIcon::ResizeVertical,
            Part::Grip => CursorIcon::Move,
        }
    }

    /// Where the part is on a box at `shape`.
    fn place(self, shape: Rect) -> Pos2 {
        let [x, z] = self.ends().map(|e| (f32::from(e) + 1.0) / 2.0);
        shape.lerp_inside(vec2(x, z))
    }
}

/// The handles of a box at `shape`; a short side has none.
pub fn handles(shape: Rect) -> impl Iterator<Item = Pos2> {
    let sides = Part::SIDES.into_iter().filter(move |part| {
        let length = match part {
            Part::North | Part::South => shape.width(),
            _ => shape.height(),
        };
        length >= SIDE_HANDLE_FROM
    });
    Part::CORNERS
        .into_iter()
        .chain(sides)
        .map(move |part| part.place(shape))
}

/// The part of a box at `shape` that lies in `area`, if any does.
fn visible(shape: Rect, area: Rect) -> Option<Rect> {
    let part = shape.intersect(area);
    (part.width() > 0.0 && part.height() > 0.0).then_some(part)
}

/// The middle of the grip of a box at `shape` on a map at `area`.
pub fn grip_centre(shape: Rect, area: Rect) -> Option<Pos2> {
    let seen = visible(shape, area)?;
    if seen.width() >= GRIP_INSIDE_FROM && seen.height() >= GRIP_INSIDE_FROM {
        return Some(seen.center());
    }
    let outside = [seen.bottom() + GRIP_OUT, seen.top() - GRIP_OUT]
        .map(|y| pos2(seen.center().x, y))
        .into_iter()
        .find(|&at| area.contains_rect(Rect::from_center_size(at, Vec2::splat(GRIP))));
    Some(outside.unwrap_or(seen.center()))
}

/// The part under the point `at`: a corner before a side before the grip.
pub fn part_at(shape: Rect, area: Rect, at: Pos2) -> Option<Part> {
    if !area.contains(at) {
        return None;
    }
    let grip = grip_centre(shape, area)?;
    let nearest = |parts: [Part; 4], reach: f32, distance: &dyn Fn(Part) -> f32| {
        parts
            .into_iter()
            .map(|p| (p, distance(p)))
            .filter(|&(_, d)| d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(p, _)| p)
    };
    // The distance to a side is that to its nearest point.
    let side = |part: Part| {
        let (mut min, mut max) = (shape.min, shape.max);
        match part {
            Part::North => max.y = min.y,
            Part::South => min.y = max.y,
            Part::West => max.x = min.x,
            _ => min.x = max.x,
        }
        at.distance(at.clamp(min, max))
    };
    nearest(Part::CORNERS, CORNER_REACH, &|p| {
        at.distance(p.place(shape))
    })
    .or_else(|| nearest(Part::SIDES, LINE_REACH, &side))
    .or_else(|| {
        Rect::from_center_size(grip, Vec2::splat(GRIP))
            .contains(at)
            .then_some(Part::Grip)
    })
}

/// What a size plate says of a side of `n` blocks.
pub fn size_text(n: i32) -> String {
    match n {
        1 => "1 block".to_string(),
        MOST => format!("{n} blocks, the largest"),
        _ => format!("{n} blocks"),
    }
}

/// The plates for the width, above the upper edge, and for the height, left of the left edge,
/// of a box at `shape`. A plate is left out when its edge is not in `area`.
pub fn label_places(shape: Rect, area: Rect, sizes: [Vec2; 2]) -> [Option<Rect>; 2] {
    let seen = shape.intersect(area);
    let inside = |plate: Rect| {
        // The low edges come last, to win where the area is smaller than the plate.
        let back = (area.max - plate.max).min(Vec2::ZERO);
        let plate = plate.translate(back);
        plate.translate((area.min - plate.min).max(Vec2::ZERO))
    };
    let top = (area.y_range().contains(shape.top()) && seen.width() > 0.0).then(|| {
        let [w, h] = [sizes[0].x, sizes[0].y];
        let at = pos2(seen.center().x - w / 2.0, shape.top() - LABEL_GAP - h);
        inside(Rect::from_min_size(at, sizes[0]))
    });
    let left = (area.x_range().contains(shape.left()) && seen.height() > 0.0).then(|| {
        let [w, h] = [sizes[1].x, sizes[1].y];
        let at = pos2(shape.left() - LABEL_GAP - w, seen.center().y - h / 2.0);
        inside(Rect::from_min_size(at, sizes[1]))
    });
    [top, left]
}

/// The top or the bottom of a box: a block inside it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Height {
    /// The block's height.
    pub y: i32,
    /// Chosen by the user; else it follows the map.
    pub set: bool,
}

/// What the heights that follow the map were last worked out from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen {
    area: BlockRect,
    cut: Option<i32>,
    /// How many of the box's regions were held.
    regions: usize,
}

/// The box of a dimension.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderBox {
    /// The blocks it covers, seen from above.
    pub area: BlockRect,
    /// The highest block inside.
    pub top: Height,
    /// The lowest block inside.
    pub bottom: Height,
    seen: Option<Seen>,
}

impl RenderBox {
    /// A new box, whose heights have yet to be worked out.
    pub fn new(area: BlockRect) -> RenderBox {
        RenderBox {
            area,
            top: Height::default(),
            bottom: Height::default(),
            seen: None,
        }
    }

    /// The box of a scene file; its heights do not follow the map.
    pub fn of_scene(bounds: SceneBox) -> RenderBox {
        let ([x0, _, z0], [x1, _, z1]) = (bounds.min, bounds.max);
        let mut held = RenderBox::new(BlockRect {
            min: [x0, z0],
            max: [x1, z1],
        });
        held.fix_heights(bounds);
        held
    }

    /// Fixes the heights at those of `bounds`, so that they no longer follow the map: those of
    /// a scene that is in a file.
    pub fn fix_heights(&mut self, bounds: SceneBox) {
        self.bottom = Height {
            y: bounds.min[1],
            set: true,
        };
        self.top = Height {
            y: bounds.max[1] - 1,
            set: true,
        };
    }

    /// The box as a scene file has it: y upwards, max outside.
    pub fn scene_box(&self) -> SceneBox {
        SceneBox {
            min: [self.area.min[0], self.bottom.y, self.area.min[1]],
            max: [self.area.max[0], self.top.y + 1, self.area.max[1]],
        }
    }

    /// Lets the heights the user has not set follow the map, in a dimension with the heights
    /// `range`, cut above `cut`. `held` is asked once for each region of the box.
    ///
    /// Regions leave memory again, so a height stays as it is while an unchanged box and cut
    /// have fewer of them than before, and after a change while they have none.
    pub fn follow(
        &mut self,
        cut: Option<i32>,
        (min, max): (i32, i32),
        held: impl FnMut(RegionPos) -> Option<RegionHeights>,
    ) {
        if self.top.set && self.bottom.set {
            return;
        }
        let (highest, lowest, regions) = extremes(self.area, held);
        if let Some(seen) = self.seen {
            let same = seen.area == self.area && seen.cut == cut;
            if same && regions < seen.regions {
                return;
            }
            if regions == 0 {
                // Only the cut can still be heeded.
                if !self.top.set {
                    let top = self.top.y.min(cut.unwrap_or(max));
                    self.top.y = if self.bottom.set {
                        top.max(self.bottom.y)
                    } else {
                        top
                    };
                }
                if !self.bottom.set {
                    self.bottom.y = self.bottom.y.min(self.top.y);
                }
                self.seen = Some(Seen {
                    area: self.area,
                    cut,
                    regions,
                });
                return;
            }
        }
        self.seen = Some(Seen {
            area: self.area,
            cut,
            regions,
        });
        if !self.top.set {
            let top = highest.map_or(max, |y| y.min(cut.unwrap_or(max)));
            self.top.y = top.clamp(min, max);
            if self.bottom.set {
                self.top.y = self.top.y.max(self.bottom.y);
            }
        }
        if !self.bottom.set {
            let bottom = lowest.map_or(min, |y| y - UNDER_FLOOR);
            self.bottom.y = bottom.clamp(min, max).min(self.top.y);
        }
    }
}

/// The highest top block of the columns of `area` and the lowest floor of the cells it
/// touches, as far as their regions are held, and how many of those are.
fn extremes(
    area: BlockRect,
    mut held: impl FnMut(RegionPos) -> Option<RegionHeights>,
) -> (Option<i32>, Option<i32>, usize) {
    let mut count = 0;
    let (mut highest, mut lowest) = (None::<i16>, None::<i16>);
    let regions = |i: usize| area.min[i].div_euclid(REGION)..=(area.max[i] - 1).div_euclid(REGION);
    for z in regions(1) {
        for x in regions(0) {
            let Some(region) = held(RegionPos { x, z }) else {
                continue;
            };
            count += 1;
            // The columns of the box within the region, first and past the last.
            let span = |i: usize, at: i32| {
                let start = at * REGION;
                let from = (area.min[i] - start).max(0) as usize;
                let to = (area.max[i] - start).min(REGION) as usize;
                (from, to)
            };
            let ((x0, x1), (z0, z1)) = (span(0, x), span(1, z));
            let side = REGION as usize;
            for row in z0..z1 {
                let columns = region.tops.get(row * side + x0..row * side + x1);
                let top = columns.and_then(|c| c.iter().copied().max());
                highest = highest.max(top.filter(|&y| y != NO_TOP));
            }
            let cell = CELL as usize;
            let cells = side / cell;
            for row in z0 / cell..z1.div_ceil(cell) {
                let span = row * cells + x0 / cell..row * cells + x1.div_ceil(cell);
                let floors = region.floors.get(span).into_iter().flatten();
                let floor = floors.copied().filter(|&y| y != NO_TOP).min();
                lowest = lowest.into_iter().chain(floor).min();
            }
        }
    }
    (highest.map(i32::from), lowest.map(i32::from), count)
}

/// What a held left button does to the box.
#[derive(Clone, Copy, Debug)]
enum Work {
    /// Draws a new box from a block, once the pointer has gone far enough.
    Draw { from: [i32; 2], begun: bool },
    /// Changes edges of the box it was at the press.
    Resize(Part, RenderBox),
    /// Moves the box it was at the press, from the point pressed on.
    Move(RenderBox, [f64; 2]),
    /// Nothing more: Escape has ended it, the button is still held.
    Cancelled,
}

#[derive(Debug)]
struct Grab {
    dim: Dimension,
    work: Work,
    /// The box before the press.
    before: Option<RenderBox>,
    press: Pos2,
    /// The pointer has left the place of the press.
    stirred: bool,
}

/// The boxes of the dimensions and how the user is changing one.
#[derive(Default)]
pub struct Boxes {
    held: HashMap<Dimension, RenderBox>,
    /// The next drag draws a box.
    drawing: bool,
    grab: Option<Grab>,
    /// The dimension of a box drawn since it was last asked.
    drawn: Option<Dimension>,
}

impl Boxes {
    /// The box of a dimension.
    pub fn get(&self, dim: Dimension) -> Option<RenderBox> {
        self.held.get(&dim).copied()
    }

    /// The box of a dimension as it stands: while a new one is being drawn, the one before.
    pub fn standing(&self, dim: Dimension) -> Option<RenderBox> {
        match &self.grab {
            Some(grab)
                if grab.dim == dim && matches!(grab.work, Work::Draw { begun: true, .. }) =>
            {
                grab.before
            }
            _ => self.get(dim),
        }
    }

    /// Drops the boxes of the other dimensions: a window has one scene and so one box.
    pub fn keep_only(&mut self, dim: Dimension) {
        self.held.retain(|&d, _| d == dim);
    }

    /// The dimension a new box was drawn in since the last call.
    pub fn take_drawn(&mut self) -> Option<Dimension> {
        self.drawn.take()
    }

    /// Replaces the box of a dimension, as when its heights change.
    pub fn set(&mut self, dim: Dimension, held: RenderBox) {
        self.held.insert(dim, held);
    }

    /// Cuts the box of `dim` to `bounds`; one wholly outside is dropped.
    pub fn cut_to(&mut self, dim: Dimension, bounds: BlockRect) {
        let Some(held) = self.held.get_mut(&dim) else {
            return;
        };
        let area = held.area;
        let min = [0, 1].map(|i| area.min[i].max(bounds.min[i]));
        let max = [0, 1].map(|i| area.max[i].min(bounds.max[i]));
        if min[0] < max[0] && min[1] < max[1] {
            held.area = BlockRect { min, max };
        } else {
            self.held.remove(&dim);
        }
    }

    /// Whether a new box is being drawn.
    pub fn drawing_new(&self) -> bool {
        let work = self.grab.as_ref().map(|g| g.work);
        matches!(work, Some(Work::Draw { begun: true, .. }))
    }

    /// Whether the next drag draws a box.
    pub fn drawing(&self) -> bool {
        self.drawing
    }

    /// Begins or ends the draw mode.
    pub fn toggle(&mut self) {
        self.drawing = !self.drawing;
    }

    /// Ends the draw mode and any drag, leaving the boxes as they are.
    pub fn stop(&mut self) {
        self.drawing = false;
        self.end_grab();
    }

    /// Lets go of what is held; whether it had drawn a box.
    fn end_grab(&mut self) -> bool {
        let Some(grab) = self.grab.take() else {
            return false;
        };
        let drawn = matches!(grab.work, Work::Draw { begun: true, .. });
        if drawn {
            self.drawn = Some(grab.dim);
        }
        drawn
    }

    /// Whether the left button belongs to the box until it is released.
    pub fn holding(&self) -> bool {
        self.grab.is_some()
    }

    /// Whether a box is being drawn, moved or resized.
    pub fn changing(&self) -> bool {
        self.grab.as_ref().is_some_and(|g| {
            matches!(
                g.work,
                Work::Draw { begun: true, .. } | Work::Resize(..) | Work::Move(..)
            )
        })
    }

    /// The pointer while the button is held.
    pub fn cursor(&self) -> Option<CursorIcon> {
        match self.grab.as_ref()?.work {
            Work::Draw { .. } => Some(CursorIcon::Crosshair),
            Work::Resize(part, _) => Some(part.cursor()),
            Work::Move(..) => Some(CursorIcon::Move),
            Work::Cancelled => None,
        }
    }

    /// The left button is pressed on the map at `at`, over the block point `point` and the
    /// part `part` of the box.
    pub fn press(&mut self, dim: Dimension, at: Pos2, point: [f64; 2], part: Option<Part>) {
        let before = self.get(dim);
        let work = if self.drawing {
            let from = point.map(|p| p.floor() as i32);
            Work::Draw { from, begun: false }
        } else {
            match (part, before) {
                (Some(Part::Grip), Some(old)) => Work::Move(old, point),
                (Some(part), Some(old)) => Work::Resize(part, old),
                _ => return,
            }
        };
        self.grab = Some(Grab {
            dim,
            work,
            before,
            press: at,
            stirred: false,
        });
    }

    /// The held pointer is at `at`, over the block point `point`; also called when only the
    /// map has moved under it.
    pub fn drag(&mut self, at: Pos2, point: [f64; 2]) {
        let Some(grab) = &mut self.grab else {
            return;
        };
        grab.stirred |= at != grab.press;
        let area = match &mut grab.work {
            Work::Draw { from, begun } => {
                *begun |= at.distance(grab.press) >= LEAST_DRAG;
                begun.then(|| drawn(*from, point.map(|p| p.floor() as i32)))
            }
            Work::Resize(part, old) => grab.stirred.then(|| resized(old.area, *part, point)),
            Work::Move(old, start) => grab.stirred.then(|| {
                let by = [0, 1].map(|i| (point[i] - start[i]).round() as i32);
                moved(old.area, by)
            }),
            Work::Cancelled => None,
        };
        if let Some(area) = area {
            let new = match grab.work {
                Work::Draw { .. } => RenderBox::new(area),
                // Moving and resizing keep the heights.
                _ => match self.held.get(&grab.dim) {
                    Some(&held) => RenderBox { area, ..held },
                    None => RenderBox::new(area),
                },
            };
            self.held.insert(grab.dim, new);
        }
    }

    /// The left button is up.
    pub fn release(&mut self) {
        if self.end_grab() {
            self.drawing = false;
        }
    }

    /// Takes Escape if the height field (`editing`), a drag or the draw mode has a use for it,
    /// in this order.
    pub fn escape(&mut self, editing: bool) -> bool {
        if editing {
            return true;
        }
        if let Some(grab) = &mut self.grab
            && !matches!(grab.work, Work::Cancelled)
        {
            grab.work = Work::Cancelled;
            match grab.before {
                Some(before) => self.held.insert(grab.dim, before),
                None => self.held.remove(&grab.dim),
            };
            return true;
        }
        std::mem::take(&mut self.drawing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_is_cut_only_where_it_lies_outside_the_world() {
        let rect = |x0, z0, x1, z1| BlockRect {
            min: [x0, z0],
            max: [x1, z1],
        };
        let dim = Dimension::Overworld;
        let bounds = rect(0, 0, 160, 160);
        let after = |area| {
            let mut boxes = Boxes::default();
            boxes.set(dim, RenderBox::new(area));
            boxes.cut_to(dim, bounds);
            boxes.get(dim)
        };
        let inside = rect(10, 20, 30, 40);
        assert_eq!(after(inside), Some(RenderBox::new(inside)));
        assert_eq!(
            after(rect(-16, 100, 48, 300)).map(|b| b.area),
            Some(rect(0, 100, 48, 160))
        );
        assert_eq!(after(rect(160, 0, 200, 40)), None);
    }

    const DIM: Dimension = Dimension::Overworld;

    fn rect(x0: i32, z0: i32, x1: i32, z1: i32) -> BlockRect {
        BlockRect {
            min: [x0, z0],
            max: [x1, z1],
        }
    }

    fn points(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
    }

    #[test]
    fn a_drawn_box_holds_both_blocks() {
        assert_eq!(drawn([2, 3], [2, 3]), rect(2, 3, 3, 4));
        assert_eq!(drawn([2, 3], [5, 7]), rect(2, 3, 6, 8));
        assert_eq!(drawn([5, 7], [2, 3]), rect(2, 3, 6, 8));
        assert_eq!(drawn([-1, 4], [1, -4]), rect(-1, -4, 2, 5));
    }

    #[test]
    fn a_drawn_side_stops_at_the_most_from_the_press() {
        assert_eq!(drawn([10, 10], [2057, 2058]), rect(10, 10, 2058, 2058));
        assert_eq!(drawn([10, 10], [9000, -9000]), rect(10, -2037, 2058, 11));
    }

    #[test]
    fn every_part_moves_its_edges() {
        let old = rect(10, 20, 30, 40);
        let to = [12.4, 25.6];
        let cases = [
            (Part::NorthWest, rect(12, 26, 30, 40)),
            (Part::North, rect(10, 26, 30, 40)),
            (Part::NorthEast, rect(10, 26, 12, 40)),
            (Part::East, rect(10, 20, 12, 40)),
            (Part::SouthEast, rect(10, 20, 12, 26)),
            (Part::South, rect(10, 20, 30, 26)),
            (Part::SouthWest, rect(12, 20, 30, 26)),
            (Part::West, rect(12, 20, 30, 40)),
        ];
        for (part, want) in cases {
            assert_eq!(resized(old, part, to), want, "{part:?}");
        }
    }

    #[test]
    fn edges_do_not_cross_nor_part_too_far() {
        let old = rect(10, 20, 30, 40);
        assert_eq!(
            resized(old, Part::NorthWest, [99.0, 99.0]),
            rect(29, 39, 30, 40)
        );
        assert_eq!(
            resized(old, Part::SouthEast, [-99.0, -99.0]),
            rect(10, 20, 11, 21)
        );
        assert_eq!(
            resized(old, Part::West, [-9000.0, 0.0]),
            rect(-2018, 20, 30, 40)
        );
        assert_eq!(
            resized(old, Part::South, [0.0, 9000.0]),
            rect(10, 20, 30, 2068)
        );
    }

    #[test]
    fn a_moved_box_keeps_its_size() {
        assert_eq!(moved(rect(1, 2, 4, 8), [-3, 5]), rect(-2, 7, 1, 13));
    }

    #[test]
    fn corner_before_side_before_grip() {
        let area = points(0.0, 0.0, 1000.0, 800.0);
        let shape = points(100.0, 100.0, 500.0, 400.0);
        let at = |x, y| part_at(shape, area, pos2(x, y));
        assert_eq!(at(100.0, 100.0), Some(Part::NorthWest));
        assert_eq!(at(107.0, 105.0), Some(Part::NorthWest));
        assert_eq!(at(506.0, 395.0), Some(Part::SouthEast));
        assert_eq!(at(495.0, 107.0), Some(Part::NorthEast));
        assert_eq!(at(96.0, 405.0), Some(Part::SouthWest));
        assert_eq!(at(300.0, 106.0), Some(Part::North));
        assert_eq!(at(300.0, 394.0), Some(Part::South));
        assert_eq!(at(94.0, 250.0), Some(Part::West));
        assert_eq!(at(506.0, 250.0), Some(Part::East));
        assert_eq!(at(300.0, 250.0), Some(Part::Grip));
        assert_eq!(at(313.0, 263.0), Some(Part::Grip));
        assert_eq!(at(315.0, 250.0), None);
        assert_eq!(at(300.0, 107.0), None);
        assert_eq!(at(93.0, 250.0), None);
    }

    #[test]
    fn a_small_box_has_its_grip_below() {
        let area = points(0.0, 0.0, 1000.0, 800.0);
        let shape = points(100.0, 100.0, 108.0, 108.0);
        assert_eq!(grip_centre(shape, area), Some(pos2(104.0, 130.0)));
        assert_eq!(part_at(shape, area, pos2(104.0, 130.0)), Some(Part::Grip));
        // All corners are near; the nearest wins.
        assert_eq!(
            part_at(shape, area, pos2(107.0, 107.0)),
            Some(Part::SouthEast)
        );
        // One short side is enough.
        let flat = points(100.0, 100.0, 500.0, 171.0);
        assert_eq!(grip_centre(flat, area), Some(pos2(300.0, 193.0)));
        assert_eq!(handles(flat).count(), 8);
        assert_eq!(handles(shape).count(), 4);
        let narrow = points(0.0, 0.0, 59.0, 60.0);
        assert_eq!(handles(narrow).count(), 6);
    }

    #[test]
    fn zoomed_in_only_the_middle_is_in_reach() {
        let area = points(0.0, 0.0, 1000.0, 800.0);
        let around = points(-5000.0, -5000.0, 5000.0, 5000.0);
        assert_eq!(grip_centre(around, area), Some(pos2(500.0, 400.0)));
        assert_eq!(part_at(around, area, pos2(500.0, 400.0)), Some(Part::Grip));
        assert_eq!(part_at(around, area, pos2(1.0, 1.0)), None);
        let away = points(2000.0, 100.0, 3000.0, 500.0);
        assert_eq!(grip_centre(away, area), None);
        assert_eq!(part_at(away, area, pos2(999.0, 300.0)), None);
    }

    #[test]
    fn size_texts() {
        assert_eq!(size_text(1), "1 block");
        assert_eq!(size_text(320), "320 blocks");
        assert_eq!(size_text(2047), "2047 blocks");
        assert_eq!(size_text(MOST), "2048 blocks, the largest");
    }

    #[test]
    fn size_plates_stay_in_the_area_and_go_with_their_edge() {
        let area = points(0.0, 0.0, 1000.0, 800.0);
        let sizes = [vec2(80.0, 24.0); 2];
        let [top, left] = label_places(points(200.0, 100.0, 600.0, 500.0), area, sizes);
        assert_eq!(top, Some(points(360.0, 66.0, 440.0, 90.0)));
        assert_eq!(left, Some(points(110.0, 288.0, 190.0, 312.0)));
        // Centred on the visible part, and held inside.
        let [top, left] = label_places(points(20.0, 10.0, 3000.0, 3000.0), area, sizes);
        assert_eq!(top, Some(points(470.0, 0.0, 550.0, 24.0)));
        assert_eq!(left, Some(points(0.0, 393.0, 80.0, 417.0)));
        let [top, left] = label_places(points(-50.0, -50.0, 500.0, 500.0), area, sizes);
        assert_eq!((top, left), (None, None));
    }

    const OVERWORLD: (i32, i32) = (-64, 319);

    /// A region whose columns and cells are all at one height, to be changed.
    fn region(top: i16, floor: i16) -> (Vec<i16>, Vec<i16>) {
        (vec![top; 512 * 512], vec![floor; 64 * 64])
    }

    fn heights((tops, floors): (Vec<i16>, Vec<i16>)) -> RegionHeights {
        RegionHeights {
            tops: tops.into(),
            floors: floors.into(),
        }
    }

    /// The top and bottom a new box gets over one region at the origin.
    fn followed(area: BlockRect, cut: Option<i32>, held: &RegionHeights) -> (i32, i32) {
        let mut made = RenderBox::new(area);
        made.follow(cut, OVERWORLD, |at| {
            (at == RegionPos { x: 0, z: 0 }).then(|| held.clone())
        });
        assert!(!made.top.set && !made.bottom.set);
        (made.top.y, made.bottom.y)
    }

    #[test]
    fn a_new_box_follows_a_hill_and_the_cut() {
        let (mut tops, mut floors) = region(64, 60);
        tops[20 * 512 + 30] = 110;
        floors[64 + 2] = 40;
        // Outside the box.
        tops[20 * 512 + 40] = 200;
        floors[64 * 5] = -30;
        let hill = heights((tops, floors));
        let area = rect(10, 10, 40, 30);
        assert_eq!(followed(area, None, &hill), (110, 36));
        assert_eq!(followed(area, Some(80), &hill), (80, 36));
        // The bottom stays at or below the top.
        assert_eq!(followed(area, Some(20), &hill), (20, 20));
        // A cell that the box only touches counts.
        assert_eq!(followed(rect(23, 15, 25, 17), None, &hill), (64, 36));
    }

    #[test]
    fn water_takes_the_bottom_down_to_its_floor() {
        let lake = heights(region(62, -20));
        assert_eq!(followed(rect(0, 0, 100, 100), None, &lake), (62, -24));
        let deep = heights(region(62, -64));
        assert_eq!(followed(rect(0, 0, 100, 100), None, &deep), (62, -64));
    }

    #[test]
    fn nothing_known_gives_the_whole_range() {
        let empty = heights(region(NO_TOP, NO_TOP));
        assert_eq!(followed(rect(0, 0, 9, 9), None, &empty), (319, -64));
        assert_eq!(followed(rect(600, 0, 700, 9), Some(5), &empty), (319, -64));
        // A box over two regions takes what the held one has.
        let part = heights(region(70, 50));
        assert_eq!(followed(rect(-5, -5, 5, 5), None, &part), (70, 46));
    }

    #[test]
    fn a_height_stays_when_regions_leave_and_follows_when_more_arrive() {
        let (low, high) = (heights(region(70, 50)), heights(region(120, 30)));
        // Over two regions; `held` says which of them are in memory.
        let follow = |made: &mut RenderBox, cut, held: [Option<&RegionHeights>; 2]| {
            made.follow(cut, OVERWORLD, |at| held[usize::from(at.x == 0)].cloned());
            (made.top.y, made.bottom.y)
        };
        let mut made = RenderBox::new(rect(-5, 0, 5, 5));
        let both = [Some(&high), Some(&low)];
        assert_eq!(follow(&mut made, None, [None, Some(&low)]), (70, 46));
        assert_eq!(follow(&mut made, None, both), (120, 26));
        assert_eq!(follow(&mut made, None, [None, Some(&low)]), (120, 26));
        assert_eq!(follow(&mut made, None, [None, None]), (120, 26));
        // A changed cut or box takes what is held, or keeps what it has.
        assert_eq!(follow(&mut made, Some(90), [None, Some(&low)]), (70, 46));
        assert_eq!(follow(&mut made, Some(60), [None, None]), (60, 46));
        assert_eq!(follow(&mut made, Some(60), [None, None]), (60, 46));
        made.area = rect(-6, 0, 5, 5);
        assert_eq!(follow(&mut made, None, [None, None]), (60, 46));
        assert_eq!(follow(&mut made, None, both), (120, 26));
    }

    #[test]
    fn a_saved_scene_keeps_its_heights() {
        let flat = heights(region(64, 60));
        let mut made = RenderBox::new(rect(0, 0, 10, 10));
        made.follow(None, OVERWORLD, |_| Some(flat.clone()));
        let saved = made.scene_box();
        made.fix_heights(saved);
        // As "Hide above" moves.
        made.follow(Some(30), OVERWORLD, |_| panic!("nothing follows"));
        assert_eq!(made.scene_box(), saved);
    }

    #[test]
    fn set_heights_are_kept() {
        let flat = heights(region(64, 60));
        let mut made = RenderBox::new(rect(0, 0, 10, 10));
        made.top = Height { y: 200, set: true };
        made.follow(None, OVERWORLD, |_| Some(flat.clone()));
        assert_eq!((made.top.y, made.bottom.y), (200, 56));
        made.bottom = Height { y: 100, set: true };
        made.follow(Some(0), OVERWORLD, |_| panic!("nothing follows"));
        assert_eq!((made.top.y, made.bottom.y), (200, 100));
        // A bottom set above the map's top holds the top up.
        made.top.set = false;
        made.follow(None, OVERWORLD, |_| Some(flat.clone()));
        assert_eq!((made.top.y, made.bottom.y), (100, 100));
    }

    #[test]
    fn moving_keeps_the_heights_and_drawing_anew_does_not() {
        let mut boxes = Boxes::default();
        let mut made = RenderBox::new(rect(0, 0, 10, 10));
        made.top = Height { y: 90, set: true };
        boxes.set(DIM, made);
        boxes.press(DIM, pos2(0.0, 0.0), [5.0, 5.0], Some(Part::Grip));
        boxes.drag(pos2(9.0, 0.0), [8.0, 5.0]);
        assert_eq!(boxes.get(DIM).map(|b| b.top), Some(made.top));
        boxes.release();
        boxes.toggle();
        boxes.press(DIM, pos2(0.0, 0.0), [50.0, 50.0], None);
        assert!(!boxes.drawing_new());
        boxes.drag(pos2(40.0, 40.0), [60.0, 60.0]);
        assert!(boxes.drawing_new());
        assert!(boxes.get(DIM).is_some_and(|b| !b.top.set && !b.bottom.set));
    }

    #[test]
    fn a_grip_outside_goes_below_above_or_into_the_middle() {
        let area = points(0.0, 0.0, 1000.0, 800.0);
        let grip = |x0, y0, x1, y1| grip_centre(points(x0, y0, x1, y1), area);
        assert_eq!(grip(100.0, 700.0, 140.0, 764.0), Some(pos2(120.0, 786.0)));
        assert_eq!(grip(100.0, 700.0, 140.0, 765.0), Some(pos2(120.0, 678.0)));
        assert_eq!(grip(100.0, 30.0, 140.0, 790.0), Some(pos2(120.0, 410.0)));
        // The plate would stick out at the side.
        assert_eq!(grip(0.0, 100.0, 10.0, 140.0), Some(pos2(5.0, 120.0)));
    }

    #[test]
    fn a_drag_draws_and_a_short_press_does_not() {
        let mut boxes = Boxes::default();
        boxes.toggle();
        boxes.press(DIM, pos2(10.0, 10.0), [-0.5, 2.5], None);
        boxes.drag(pos2(13.0, 10.0), [8.0, 2.5]);
        assert!(!boxes.changing());
        boxes.release();
        assert!(boxes.drawing() && boxes.get(DIM).is_none());
        boxes.press(DIM, pos2(10.0, 10.0), [-0.5, 2.5], None);
        boxes.drag(pos2(14.0, 10.0), [8.0, 2.5]);
        assert!(boxes.changing());
        boxes.release();
        assert!(!boxes.drawing());
        assert_eq!(boxes.get(DIM).map(|b| b.area), Some(rect(-1, 2, 9, 3)));
        assert!(boxes.get(Dimension::Nether).is_none());
    }

    #[test]
    fn only_a_drawn_box_is_told_and_it_is_the_only_one() {
        let nether = Dimension::Nether;
        let old = RenderBox::new(rect(0, 0, 10, 10));
        let mut boxes = Boxes::default();
        boxes.set(DIM, old);
        // Moving is not drawing.
        boxes.press(DIM, pos2(5.0, 5.0), [3.0, 3.0], Some(Part::Grip));
        boxes.drag(pos2(40.0, 5.0), [9.0, 3.0]);
        boxes.release();
        assert_eq!(boxes.take_drawn(), None);
        let moved = boxes.get(DIM);
        // While a box is drawn the one before stands.
        boxes.toggle();
        boxes.press(DIM, pos2(0.0, 0.0), [50.0, 50.0], None);
        boxes.drag(pos2(40.0, 40.0), [60.0, 60.0]);
        assert_eq!(boxes.standing(DIM), moved);
        assert_ne!(boxes.get(DIM), moved);
        assert!(boxes.escape(false));
        boxes.release();
        assert_eq!(boxes.take_drawn(), None, "taken back");
        boxes.press(nether, pos2(0.0, 0.0), [50.0, 50.0], None);
        boxes.drag(pos2(40.0, 40.0), [60.0, 60.0]);
        boxes.release();
        assert_eq!(boxes.take_drawn(), Some(nether));
        assert_eq!(boxes.take_drawn(), None);
        boxes.keep_only(nether);
        assert!(boxes.get(DIM).is_none() && boxes.get(nether).is_some());
        // A drag that a change of tab ends has drawn its box too.
        boxes.toggle();
        boxes.press(DIM, pos2(0.0, 0.0), [0.0, 0.0], None);
        boxes.drag(pos2(40.0, 40.0), [9.0, 9.0]);
        boxes.stop();
        assert_eq!(boxes.take_drawn(), Some(DIM));
    }

    #[test]
    fn a_press_alone_changes_nothing() {
        let mut boxes = Boxes::default();
        let area = rect(0, 0, 10, 10);
        boxes.held.insert(DIM, RenderBox::new(area));
        boxes.press(DIM, pos2(5.0, 5.0), [13.0, 5.0], Some(Part::East));
        boxes.drag(pos2(5.0, 5.0), [13.0, 5.0]);
        assert_eq!(boxes.get(DIM).map(|b| b.area), Some(area));
        boxes.drag(pos2(6.0, 5.0), [14.0, 5.0]);
        assert_eq!(boxes.get(DIM).map(|b| b.area), Some(rect(0, 0, 14, 10)));
        boxes.release();
        boxes.press(DIM, pos2(5.0, 5.0), [3.2, 3.2], Some(Part::Grip));
        boxes.drag(pos2(9.0, 5.0), [5.9, 3.0]);
        assert_eq!(boxes.get(DIM).map(|b| b.area), Some(rect(3, 0, 17, 10)));
    }

    #[test]
    fn escape_goes_to_field_drag_mode_and_then_on() {
        let mut boxes = Boxes::default();
        let area = rect(0, 0, 10, 10);
        boxes.held.insert(DIM, RenderBox::new(area));
        boxes.toggle();
        boxes.press(DIM, pos2(0.0, 0.0), [50.0, 50.0], None);
        boxes.drag(pos2(40.0, 40.0), [60.0, 60.0]);
        assert_ne!(boxes.get(DIM).map(|b| b.area), Some(area));
        assert!(boxes.escape(true));
        assert!(boxes.changing() && boxes.drawing());
        assert!(boxes.escape(false));
        assert_eq!(boxes.get(DIM).map(|b| b.area), Some(area));
        // The button is still held, and does no more.
        boxes.drag(pos2(80.0, 80.0), [90.0, 90.0]);
        assert_eq!(boxes.get(DIM).map(|b| b.area), Some(area));
        assert!(boxes.holding() && !boxes.changing() && boxes.drawing());
        assert!(boxes.escape(false));
        assert!(!boxes.drawing());
        assert!(!boxes.escape(false));
        boxes.release();
        assert!(!boxes.holding());
    }

    #[test]
    fn escape_takes_back_a_first_box() {
        let mut boxes = Boxes::default();
        boxes.toggle();
        boxes.press(DIM, pos2(0.0, 0.0), [0.0, 0.0], None);
        boxes.drag(pos2(40.0, 40.0), [9.0, 9.0]);
        assert!(boxes.escape(false));
        assert!(boxes.get(DIM).is_none());
    }
}
