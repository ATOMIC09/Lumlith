//! The arithmetic of the map view: which blocks and tiles are where on the screen.
//! Sizes and places are physical pixels, x to the east and z to the south.

use map::{MapLevel, TILE_PIXELS, TileKey};

mod flight;

/// How long the view glides to a new zoom level, in seconds.
const GLIDE: f64 = 0.12;

/// How the shown view moves to the resting one.
#[derive(Debug, Clone, Copy)]
enum Motion {
    Glide(Glide),
    Flight(flight::Flight),
}

/// A running zoom motion.
#[derive(Debug, Clone, Copy)]
struct Glide {
    /// The scale shown when it began, in pixels per block.
    from: f64,
    /// The block that stays at `at`.
    anchor: [f64; 2],
    at: [f64; 2],
    begun: f64,
}

/// What is on screen at one moment.
#[derive(Debug, Clone, Copy)]
struct Shown {
    /// Pixels per block.
    scale: f64,
    /// The block at the top left corner.
    corner: [f64; 2],
}

impl Shown {
    fn block(&self, at: [f64; 2]) -> [f64; 2] {
        [0, 1].map(|i| self.corner[i] + at[i] / self.scale)
    }
}

/// The part of the map on screen, at one of the map's levels.
#[derive(Debug, Clone)]
pub struct MapView {
    level: MapLevel,
    /// The top left corner in pixels of the level, so that tile pixels meet screen pixels.
    origin: [i64; 2],
    /// The part of the drags that has not yet made a whole pixel.
    carry: [f64; 2],
    size: [u32; 2],
    motion: Option<Motion>,
}

/// Pixels per block of a level.
fn scale(level: MapLevel) -> f64 {
    level.pixels_per_block() as f64 / level.blocks_per_pixel() as f64
}

impl MapView {
    /// A view with the block corner `centre` in its middle.
    pub fn new(level: MapLevel, centre: [i32; 2], size: [u32; 2]) -> MapView {
        let mut view = MapView {
            level,
            origin: [0; 2],
            carry: [0.0; 2],
            size,
            motion: None,
        };
        view.centre_on(centre.map(f64::from));
        view
    }

    /// The resting view whose top left corner is `origin` in pixels of the level.
    pub fn resting(level: MapLevel, origin: [i64; 2], size: [u32; 2]) -> MapView {
        MapView {
            level,
            origin,
            carry: [0.0; 2],
            size,
            motion: None,
        }
    }

    /// The level the view rests at or glides to.
    pub fn level(&self) -> MapLevel {
        self.level
    }

    /// The size of the view.
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// The top left corner of the resting view in pixels of the level.
    pub fn origin(&self) -> [i64; 2] {
        self.origin
    }

    /// Changes the size and keeps the block in the middle.
    pub fn resize(&mut self, size: [u32; 2]) {
        if size == self.size {
            return;
        }
        for (i, &new) in size.iter().enumerate() {
            // Whole halves, so that going back and forth does not creep.
            self.origin[i] += i64::from(self.size[i] / 2) - i64::from(new / 2);
        }
        self.size = size;
        self.motion = None;
    }

    /// The point in blocks in the middle of the resting view.
    pub fn centre(&self) -> [f64; 2] {
        let s = scale(self.level);
        [0, 1].map(|i| (self.origin[i] as f64 + f64::from(self.size[i]) / 2.0) / s)
    }

    /// Puts a point in blocks in the middle.
    pub fn centre_on(&mut self, centre: [f64; 2]) {
        let s = scale(self.level);
        self.origin =
            [0, 1].map(|i| (centre[i] * s - f64::from(self.size[i]) / 2.0).round() as i64);
        self.carry = [0.0; 2];
        self.motion = None;
    }

    /// Moves the map along with the pointer.
    pub fn drag(&mut self, delta: [f32; 2]) {
        for (i, &d) in delta.iter().enumerate() {
            self.carry[i] += f64::from(d);
            let whole = self.carry[i].round();
            self.origin[i] -= whole as i64;
            self.carry[i] -= whole;
        }
        self.motion = None;
    }

    /// Goes `steps` levels closer (negative: farther), keeping the block under `at` there.
    pub fn zoom(&mut self, steps: i32, at: [f32; 2], now: f64) {
        self.halt(now);
        let all = MapLevel::ALL;
        let index = all.iter().position(|&l| l == self.level).unwrap_or(0) as i32;
        let next = index.saturating_sub(steps).clamp(0, all.len() as i32 - 1);
        if next == index {
            return;
        }
        let shown = self.shown(now);
        let at = at.map(f64::from);
        let anchor = shown.block(at);
        self.level = all[next as usize];
        let s = scale(self.level);
        self.origin = [0, 1].map(|i| (anchor[i] * s - at[i]).round() as i64);
        self.carry = [0.0; 2];
        self.glide(shown.scale, anchor, at, now);
    }

    /// Starts the glide from the scale `from` with the block `anchor` held at `at`.
    fn glide(&mut self, from: f64, anchor: [f64; 2], at: [f64; 2], begun: f64) {
        self.motion = Some(Motion::Glide(Glide {
            from,
            anchor,
            at,
            begun,
        }));
    }

    /// Whether the view is still gliding or flying.
    pub fn moving(&self, now: f64) -> bool {
        match self.motion {
            Some(Motion::Glide(g)) => now - g.begun < GLIDE,
            Some(Motion::Flight(f)) => f.share(now).is_some(),
            None => false,
        }
    }

    fn shown(&self, now: f64) -> Shown {
        let to = scale(self.level);
        let rest = || Shown {
            scale: to,
            corner: self.origin.map(|o| o as f64 / to),
        };
        match self.motion {
            Some(Motion::Glide(m)) if self.moving(now) => {
                let left = 1.0 - ((now - m.begun) / GLIDE).max(0.0);
                let eased = 1.0 - left * left * left;
                let scale = m.from * (to / m.from).powf(eased);
                Shown {
                    scale,
                    corner: [0, 1].map(|i| m.anchor[i] - m.at[i] / scale),
                }
            }
            Some(Motion::Flight(f)) => match f.share(now) {
                Some(share) => f.shown(share, self.size),
                None => rest(),
            },
            _ => rest(),
        }
    }

    /// The point in blocks under a pixel of the shown view.
    pub fn point_at(&self, at: [f32; 2], now: f64) -> [f64; 2] {
        self.shown(now).block(at.map(f64::from))
    }

    /// The block under a pixel of the shown view.
    pub fn block_at(&self, at: [f32; 2], now: f64) -> [i32; 2] {
        self.point_at(at, now).map(|b| b.floor() as i32)
    }

    /// The pixel of the shown view at a point in blocks.
    pub fn pixel_of(&self, point: [f64; 2], now: f64) -> [f64; 2] {
        let shown = self.shown(now);
        [0, 1].map(|i| (point[i] - shown.corner[i]) * shown.scale)
    }

    /// Left, top, right and bottom of a tile of any level in the shown view.
    pub fn tile_rect(&self, key: TileKey, now: f64) -> [f64; 4] {
        self.rect(key.area(), now)
    }

    /// Left, top, right and bottom of a block area `[x0, z0, x1, z1]` in the shown view.
    pub fn rect(&self, area: [i32; 4], now: f64) -> [f64; 4] {
        let shown = self.shown(now);
        [0, 1, 2, 3].map(|i| (f64::from(area[i]) - shown.corner[i % 2]) * shown.scale)
    }

    /// The blocks touched by the resting view `[x0, z0, x1, z1]`, max exclusive.
    pub fn area(&self) -> [i32; 4] {
        let s = scale(self.level);
        let [x0, z0] = self.origin.map(|o| (o as f64 / s).floor() as i32);
        if self.size.contains(&0) {
            return [x0, z0, x0, z0];
        }
        let [x1, z1] =
            [0, 1].map(|i| ((self.origin[i] + i64::from(self.size[i])) as f64 / s).ceil() as i32);
        [x0, z0, x1, z1]
    }

    /// The tiles of the view's level that touch the resting view, the nearest to `at`
    /// (default: the middle) first.
    pub fn wanted(&self, at: Option<[f32; 2]>) -> Vec<TileKey> {
        let at = match at {
            Some(at) => at.map(f64::from),
            None => self.size.map(|n| f64::from(n) / 2.0),
        };
        let side = TILE_PIXELS as f64;
        let distance = |key: &TileKey| {
            let x = (f64::from(key.x) + 0.5) * side - self.origin[0] as f64 - at[0];
            let z = (f64::from(key.z) + 0.5) * side - self.origin[1] as f64 - at[1];
            x * x + z * z
        };
        let mut tiles = TileKey::touching(self.level, self.area());
        tiles.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        tiles
    }

    /// Moves the view so that its middle lies inside the block area.
    pub fn keep_near(&mut self, bounds: [i32; 4]) {
        let s = scale(self.level);
        let mut origin = self.origin;
        for (i, o) in origin.iter_mut().enumerate() {
            let half = f64::from(self.size[i]) / 2.0;
            let least = (f64::from(bounds[i]) * s - half).ceil() as i64;
            let most = (f64::from(bounds[i + 2]) * s - half).floor() as i64;
            // Not `clamp`: an area smaller than a pixel can leave `most` below `least`.
            *o = (*o).min(most).max(least);
        }
        if origin != self.origin {
            self.origin = origin;
            self.carry = [0.0; 2];
            self.motion = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [u32; 2] = [1001, 700];
    const CENTRES: [[i32; 2]; 5] = [
        [0, 0],
        [-12345, -67],
        [7001, -3],
        [30_000_000, -30_000_000],
        [-30_000_000, 30_000_000],
    ];

    /// Every level with every centre.
    fn views() -> impl Iterator<Item = MapView> {
        MapLevel::ALL
            .into_iter()
            .flat_map(|level| CENTRES.map(|c| MapView::new(level, c, SIZE)))
    }

    /// The point in blocks under a pixel, not floored.
    fn point(view: &MapView, at: [f32; 2], now: f64) -> [f64; 2] {
        view.shown(now).block(at.map(f64::from))
    }

    /// How far apart two points in blocks are, in pixels of the view's level.
    fn pixels(view: &MapView, a: [f64; 2], b: [f64; 2]) -> f64 {
        (a[0] - b[0]).abs().max((a[1] - b[1]).abs()) * scale(view.level())
    }

    #[test]
    fn rest_is_pixel_exact() {
        for view in views() {
            let level = view.level();
            for key in view.wanted(None) {
                let rect = view.tile_rect(key, 0.0);
                assert!(rect.iter().all(|v| v.fract() == 0.0), "{rect:?}");
                assert_eq!([rect[2] - rect[0], rect[3] - rect[1]], [512.0, 512.0]);
                let [x, z] = view.origin();
                assert_eq!(rect[0], f64::from(key.x) * 512.0 - x as f64);
                assert_eq!(rect[1], f64::from(key.z) * 512.0 - z as f64);
            }
            assert_eq!(view.level(), level);
            assert_eq!(view.size(), SIZE);
        }
    }

    #[test]
    fn centre_and_resize() {
        for mut view in views() {
            let middle = view.centre();
            assert_eq!(
                view.block_at([500.5, 350.0], 0.0),
                middle.map(|c| c.floor() as i32)
            );
            let origin = view.origin();
            view.resize([640, 481]);
            assert!(pixels(&view, view.centre(), middle) <= 1.0);
            view.resize(SIZE);
            assert_eq!(view.origin(), origin);
            view.centre_on([-99.25, 41.5]);
            assert!(pixels(&view, view.centre(), [-99.25, 41.5]) <= 0.5);
        }
    }

    #[test]
    fn drags_move_the_map_and_add_up() {
        for mut view in views() {
            let [x, z] = view.origin();
            view.drag([10.0, -4.0]);
            assert_eq!(view.origin(), [x - 10, z + 4]);
            for _ in 0..300 {
                view.drag([0.3, -0.3]);
            }
            assert_eq!(view.origin(), [x - 100, z + 94]);
        }
    }

    #[test]
    fn zoom_keeps_the_block_under_the_pointer() {
        let at = [123.0, 640.0];
        for view in views() {
            for steps in [1, -1, 3] {
                let mut zoomed = view.clone();
                let before = point(&zoomed, at, 1.0);
                zoomed.zoom(steps, at, 1.0);
                if zoomed.level() == view.level() {
                    assert!(!zoomed.moving(1.0));
                    continue;
                }
                assert!(zoomed.moving(1.0) && zoomed.moving(1.11));
                assert!(!zoomed.moving(1.13));
                for now in [1.0, 1.06, 1.119, 1.2] {
                    assert!(pixels(&zoomed, point(&zoomed, at, now), before) <= 1.0);
                }
            }
        }
    }

    #[test]
    fn zoom_glides_from_the_old_scale_to_the_new() {
        let mut view = MapView::new(MapLevel::ONE, [0, 0], SIZE);
        view.zoom(1, [10.0, 10.0], 0.0);
        assert_eq!(view.shown(0.0).scale, 1.0);
        let middle = view.shown(0.06).scale;
        // Ease-out: more than half the way after half the time.
        assert!(middle > 2f64.sqrt() && middle < 2.0);
        assert_eq!(view.shown(0.2).scale, 2.0);
    }

    #[test]
    fn zoom_is_held_at_the_ends() {
        let mut view = MapView::new(MapLevel::ONE, [-5, 9], SIZE);
        view.zoom(100, [0.0, 0.0], 0.0);
        assert_eq!(view.level(), MapLevel::ALL[0]);
        view.zoom(i32::MIN, [0.0, 0.0], 1.0);
        assert_eq!(view.level(), MapLevel::ALL[12]);
    }

    #[test]
    fn the_wheel_reaches_four_levels_past_the_textures() {
        let mut view = MapView::new(MapLevel::new(1, 16).unwrap(), [-5, 9], SIZE);
        for (now, pixels) in [(1.0, 32), (2.0, 64), (3.0, 128), (4.0, 256), (5.0, 256)] {
            view.zoom(1, [10.0, 10.0], now);
            assert_eq!(view.level().pixels_per_block(), pixels);
        }
    }

    #[test]
    fn zoom_in_and_out_returns() {
        let at = [77.0, 333.0];
        for view in views() {
            // Once at rest and once during the motion.
            for later in [1.0, 0.05] {
                for steps in [1, -1] {
                    let mut back = view.clone();
                    back.zoom(steps, at, 0.0);
                    if back.level() == view.level() {
                        continue;
                    }
                    back.zoom(-steps, at, later);
                    assert_eq!(back.level(), view.level());
                    for i in 0..2 {
                        assert!((back.origin()[i] - view.origin()[i]).abs() <= 1);
                    }
                }
            }
        }
    }

    #[test]
    fn a_zoom_during_a_motion_does_not_jump() {
        let key = |level| TileKey { level, x: 0, z: 0 };
        for mut view in views() {
            let tile = key(view.level());
            view.zoom(1, [10.0, 600.0], 0.0);
            let before = view.tile_rect(tile, 0.04);
            let under = point(&view, [900.0, 20.0], 0.04);
            view.zoom(-2, [900.0, 20.0], 0.04);
            let after = view.tile_rect(tile, 0.04);
            for i in 0..4 {
                assert!((before[i] - after[i]).abs() < 1e-6, "{before:?} {after:?}");
            }
            for now in [0.04, 0.09, 0.2] {
                assert!(pixels(&view, point(&view, [900.0, 20.0], now), under) <= 1.0);
            }
        }
    }

    #[test]
    fn drag_and_centre_on_end_a_motion() {
        let mut view = MapView::new(MapLevel::ONE, [0, 0], SIZE);
        view.zoom(1, [1.0, 1.0], 0.0);
        view.drag([1.0, 0.0]);
        assert!(!view.moving(0.01));
        view.zoom(1, [1.0, 1.0], 1.0);
        view.centre_on([0.0, 0.0]);
        assert!(!view.moving(1.01));
    }

    #[test]
    fn blocks_west_and_north_of_zero() {
        for level in MapLevel::ALL {
            let view = MapView::new(level, [0, 0], [1000, 700]);
            let block = view.block_at([499.5, 349.5], 0.0);
            assert!(block[0] < 0 && block[1] < 0);
            assert_eq!(view.block_at([500.0, 350.0], 0.0), [0, 0]);
        }
    }

    #[test]
    fn wanted_tiles_cover_the_view_and_no_more() {
        for mut view in views() {
            for drag in [[0.0, 0.0], [511.0, -1.0], [1.0, 513.0]] {
                view.drag(drag);
                let tiles = view.wanted(None);
                let mut covered = 0.0;
                for &key in &tiles {
                    let [l, t, r, b] = view.tile_rect(key, 0.0);
                    let wide = r.min(1001.0) - l.max(0.0);
                    let high = b.min(700.0) - t.max(0.0);
                    assert!(wide > 0.0 && high > 0.0);
                    covered += wide * high;
                }
                assert_eq!(covered, 1001.0 * 700.0);
                let area = view.area();
                assert_eq!(area[..2], view.block_at([0.0, 0.0], 0.0));
                assert!(area[2] > view.block_at([1000.9, 0.0], 0.0)[0]);
            }
        }
    }

    #[test]
    fn wanted_tiles_start_nearest() {
        for view in views() {
            for at in [None, Some([1.0, 1.0]), Some([999.0, 698.0])] {
                let [x, z] = at.unwrap_or([500.5, 350.0]).map(f64::from);
                let [l, t, r, b] = view.tile_rect(view.wanted(at)[0], 0.0);
                assert!(l <= x && x <= r && t <= z && z <= b);
            }
        }
        assert!(
            MapView::new(MapLevel::ALL[0], [0, 0], [0, 0])
                .wanted(None)
                .is_empty()
        );
    }

    #[test]
    fn keep_near_brings_the_middle_back() {
        let bounds = [-3000, -100, 500, 2000];
        for mut view in views() {
            for start in [[-90000.0, 90000.0], [90000.0, -90000.0], [-7.0, 3.0]] {
                view.centre_on(start);
                let origin = view.origin();
                view.keep_near(bounds);
                let [x, z] = view.centre();
                let slack = 1.0 / scale(view.level());
                assert!((-3000.0 - slack..=500.0 + slack).contains(&x), "{x}");
                assert!((-100.0 - slack..=2000.0 + slack).contains(&z), "{z}");
                if start == [-7.0, 3.0] {
                    assert_eq!(view.origin(), origin);
                }
            }
        }
    }
}
