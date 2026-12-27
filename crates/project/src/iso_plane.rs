//! The plane of the isometric view's tiles, and which regions a tile needs.
//!
//! With parallel rays a point of the world lies at a fixed place (u, v) of the picture's plane:
//! u to the right and v down, in blocks. A move of the view only shifts the picture, so the plane
//! is cut into tiles as the map is, with tile (0, 0) at the plane's origin.

use map::{TILE_PIXELS, TileKey};
use trace::Camera;
use world::RegionPos;

use crate::IsoView;

/// The pitch of the isometric view in degrees, looking down.
pub const ISO_PITCH: f64 = 30.0;
/// Regions whose blocks come this near to what a tile shows count, for their bounced light.
const NEAR: f64 = 32.0;
/// The longest shadow that is looked for, in blocks.
const LONGEST_SHADOW: f64 = 128.0;
/// The height shadows are measured to: the sea's.
const GROUND: f64 = 62.0;

/// Blocks along one side of a region.
const SIDE: f64 = iso::REGION_SIDE as f64;

/// The plane of one side of the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IsoPlane {
    yaw: f64,
    right: [f64; 3],
    up: [f64; 3],
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The camera of `yaw` with parallel rays, `height` blocks high, its eye at the origin.
fn camera(yaw: f64, [width, height]: [u32; 2], blocks_high: f64) -> Camera {
    Camera {
        eye: [0.0; 3],
        yaw,
        pitch: ISO_PITCH,
        fov: 90.0,
        horizontal_fov: false,
        width,
        height,
        ortho: Some(blocks_high),
        blur: 0.0,
        sharp: f64::INFINITY,
        panorama: false,
    }
}

impl IsoPlane {
    /// The plane seen from `yaw` degrees.
    pub fn new(yaw: f64) -> IsoPlane {
        let c = camera(yaw, [1, 1], 1.0);
        IsoPlane {
            yaw,
            right: c.right(),
            up: c.up(),
        }
    }

    /// Where the world point `p` lies on the plane: (u, v) in blocks.
    pub fn to_plane(&self, p: [f64; 3]) -> [f64; 2] {
        [dot(p, self.right), -dot(p, self.up)]
    }

    /// The world point at height `y` that lies at (u, v) on the plane.
    pub fn at_height(&self, [u, v]: [f64; 2], y: f64) -> [f64; 3] {
        // In the ground, `right` and `away` (the far side of the picture) are at right angles,
        // and `up` points along `away` with the length sin(pitch).
        let slope = (self.up[0].hypot(self.up[2]), self.up[1]);
        let away = [self.up[0] / slope.0, self.up[2] / slope.0];
        let w = (-v - y * slope.1) / slope.0;
        [
            u * self.right[0] + w * away[0],
            y,
            u * self.right[2] + w * away[1],
        ]
    }

    /// The camera of a tile, its rays starting at height `y`.
    pub fn tile_camera(&self, key: TileKey, y: f64) -> Camera {
        self.padded_camera(key, y, 0)
    }

    /// [`IsoPlane::tile_camera`] with `margin` more pixels on each side, those of the tiles around.
    pub fn padded_camera(&self, key: TileKey, y: f64, margin: u32) -> Camera {
        let side = f64::from(key.level.tile_blocks());
        let centre = [
            (f64::from(key.x) + 0.5) * side,
            (f64::from(key.z) + 0.5) * side,
        ];
        let tile = TILE_PIXELS as u32;
        let pixels = tile + 2 * margin;
        let high = side * f64::from(pixels) / f64::from(tile);
        let mut c = camera(self.yaw, [pixels, pixels], high);
        c.eye = self.at_height(centre, y);
        c
    }

    /// `camera` (of this plane's side) moved by less than a pixel, so that its pixels are those
    /// of the tiles, and the image's place on the plane in pixels: its left and top edge.
    pub fn on_grid(&self, camera: &Camera, pixels_per_block: f64) -> (Camera, [i64; 2]) {
        let centre = self.to_plane(camera.eye);
        let size = [camera.width, camera.height].map(f64::from);
        let edge: [f64; 2] =
            std::array::from_fn(|k| (centre[k] * pixels_per_block - size[k] / 2.0).round());
        let shift: [f64; 2] =
            std::array::from_fn(|k| (edge[k] + size[k] / 2.0) / pixels_per_block - centre[k]);
        let mut moved = *camera;
        moved.eye = std::array::from_fn(|a| {
            camera.eye[a] + self.right[a] * shift[0] - self.up[a] * shift[1]
        });
        (moved, edge.map(|e| e as i64))
    }

    /// The camera of a whole view, its rays starting at height `y`; its pixels are those of the
    /// tiles when its origin is whole.
    pub(crate) fn view_camera(&self, view: &IsoView, y: f64) -> Camera {
        let scale = view.pixels_per_block;
        let centre: [f64; 2] =
            std::array::from_fn(|k| (view.origin[k] + f64::from(view.size[k]) / 2.0) / scale);
        let mut c = camera(self.yaw, view.size, f64::from(view.size[1]) / scale);
        c.eye = self.at_height(centre, y);
        c
    }

    /// The area of the plane a tile covers with `pad` blocks around it: left, top, right and
    /// bottom in blocks.
    fn area(key: TileKey, pad: f64) -> [f64; 4] {
        let side = f64::from(key.level.tile_blocks());
        let [u, v] = [f64::from(key.x) * side, f64::from(key.z) * side];
        [u - pad, v - pad, u + side + pad, v + side + pad]
    }

    /// The corners in the ground (x, z) of the columns that can show in `area` of the plane with
    /// blocks from height `low` to `high`.
    fn footprint(&self, [u0, v0, u1, v1]: [f64; 4], low: f64, high: f64) -> [[f64; 2]; 4] {
        // Higher blocks show higher up, so the near edge comes from the highest.
        [(u0, v1, high), (u1, v1, high), (u0, v0, low), (u1, v0, low)].map(|(u, v, y)| {
            let p = self.at_height([u, v], y);
            [p[0], p[2]]
        })
    }

    /// True when blocks of the region, which lie from height `low` to `top`, can show in the tile
    /// or within `pad` blocks of it.
    pub fn shows(&self, key: TileKey, pad: f64, region: RegionPos, low: i32, top: i32) -> bool {
        self.sees(Self::area(key, pad), region, low, top)
    }

    /// The same for any area of the plane; the view has to look from a side.
    pub(crate) fn sees(&self, area: [f64; 4], region: RegionPos, low: i32, top: i32) -> bool {
        let corners = self.footprint(area, f64::from(low), f64::from(top));
        overlaps(&corners, self.axes(), region, 0.0)
    }

    /// True when the region can light or shade what the tile and `pad` blocks around it show: it lies within [`NEAR`] of it,
    /// or towards the sun within the longest shadow. `low` and `high` bound what the tile shows.
    pub fn lights(
        &self,
        key: TileKey,
        pad: f64,
        region: RegionPos,
        (low, high): (i32, i32),
        shadow: [f64; 2],
    ) -> bool {
        let base = self.footprint(Self::area(key, pad), f64::from(low), f64::from(high));
        let mut points = base.to_vec();
        points.extend(base.map(|p| [p[0] + shadow[0], p[1] + shadow[1]]));
        let mut axes = self.axes().to_vec();
        // Without a shadow there is no such edge, and a zero axis would separate everything.
        if shadow != [0.0; 2] {
            axes.push([-shadow[1], shadow[0]]);
        }
        overlaps(&points, &axes, region, NEAR)
    }

    /// The directions that can separate a footprint from a region.
    fn axes(&self) -> &'static [[f64; 2]] {
        // The sides of the view lie at 45 degrees to the blocks, so the same four serve all.
        &[[1.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, -1.0]]
    }

    /// The blocks of the region on the plane are around this point, for distances.
    pub fn region_centre(&self, region: RegionPos) -> [f64; 2] {
        self.to_plane([
            (f64::from(region.x) + 0.5) * SIDE,
            GROUND,
            (f64::from(region.z) + 0.5) * SIDE,
        ])
    }
}

/// Where the shadow of a block of the dimension's height reaches back to: the way from a shaded
/// point towards the sun or the moon, in the ground, at most [`LONGEST_SHADOW`] long. Zero when
/// `towards` is not above the ground.
pub(crate) fn shadow_reach(towards: [f64; 3], max_y: i32) -> [f64; 2] {
    let flat = towards[0].hypot(towards[2]);
    if towards[1] <= 0.0 || flat < 1e-9 {
        return [0.0; 2];
    }
    let length = ((f64::from(max_y) - GROUND) * flat / towards[1]).clamp(0.0, LONGEST_SHADOW);
    [towards[0] / flat * length, towards[2] / flat * length]
}

/// True when the convex hull of `points` and the region, grown by `grow` blocks, overlap; `axes`
/// must hold the normals of the hull's edges and those of the region's.
fn overlaps(points: &[[f64; 2]], axes: &[[f64; 2]], region: RegionPos, grow: f64) -> bool {
    let (x, z) = (f64::from(region.x) * SIDE, f64::from(region.z) * SIDE);
    let square = [
        [x - grow, z - grow],
        [x + SIDE + grow, z - grow],
        [x - grow, z + SIDE + grow],
        [x + SIDE + grow, z + SIDE + grow],
    ];
    let range = |points: &[[f64; 2]], a: [f64; 2]| {
        points
            .iter()
            .map(|p| p[0] * a[0] + p[1] * a[1])
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            })
    };
    axes.iter().all(|&a| {
        let (p, s) = (range(points, a), range(&square, a));
        // Touching only at an edge does not count.
        p.0 < s.1 - 1e-6 && s.0 < p.1 - 1e-6
    })
}

#[cfg(test)]
mod tests {
    use map::MapLevel;

    use super::*;

    fn key(x: i32, z: i32) -> TileKey {
        let level = MapLevel::new(1, 1).unwrap();
        TileKey { level, x, z }
    }

    #[test]
    fn a_point_goes_to_the_plane_and_back() {
        for yaw in [45.0, 135.0, 225.0, 315.0] {
            let plane = IsoPlane::new(yaw);
            let p = [123.5, 70.0, -456.25];
            let q = plane.at_height(plane.to_plane(p), p[1]);
            assert!((0..3).all(|a| (p[a] - q[a]).abs() < 1e-9), "{yaw} {q:?}");
            // Higher is further up on the screen.
            let above = plane.to_plane([p[0], p[1] + 10.0, p[2]]);
            assert!(above[1] < plane.to_plane(p)[1]);
        }
    }

    #[test]
    fn a_tile_camera_looks_at_the_tile() {
        let plane = IsoPlane::new(45.0);
        let camera = plane.tile_camera(key(2, -1), 100.0);
        let (origin, dir) = camera.ray_from(0.0, 0.0);
        let at = plane.to_plane(origin);
        assert!((at[0] - 1024.0).abs() < 1e-9 && (at[1] + 512.0).abs() < 1e-9);
        // The whole ray stays at this place of the plane.
        let far: [f64; 3] = std::array::from_fn(|a| origin[a] + dir[a] * 50.0);
        let along = plane.to_plane(far);
        assert!((along[0] - at[0]).abs() < 1e-9 && (along[1] - at[1]).abs() < 1e-9);
    }

    #[test]
    fn the_closest_levels_are_exact_at_a_far_block() {
        for p in [128.0, 256.0] {
            let level = MapLevel::new(1, p as usize).unwrap();
            let side = f64::from(level.tile_blocks());
            for yaw in [45.0, 135.0, 225.0, 315.0] {
                let plane = IsoPlane::new(yaw);
                for x in [30_000_000.0, -30_000_000.0] {
                    let at = plane.to_plane([x, 64.0, x]);
                    let [tx, tz] = at.map(|v| (v / side).floor() as i32);
                    let key = TileKey {
                        level,
                        x: tx,
                        z: tz,
                    };
                    let tile = plane.tile_camera(key, 100.0);
                    // The tile's left and top edge, in pixels of the level.
                    let edge = [tx, tz].map(|t| i64::from(t) * TILE_PIXELS as i64);
                    let (_, found) = plane.on_grid(&tile, p);
                    assert_eq!(found, edge, "{yaw} {x} {p}");
                    // The box of the card's table starts near the tile.
                    let corner = tile.eye.map(|v| (v as i32).div_euclid(512) * 512);
                    let card = gpu::CameraParams::on_plane(&tile, corner, 100).unwrap();
                    let exact = tile.eye.map(|v| v.rem_euclid(512.0));
                    for k in [0, 2] {
                        let off = (f64::from(card.eye[k]) - exact[k]).rem_euclid(512.0);
                        assert!(off.min(512.0 - off) * p < 0.1, "{yaw} {x} {p}: {off}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_region_shows_in_the_tiles_it_projects_into() {
        for yaw in [45.0, 135.0, 225.0, 315.0] {
            let plane = IsoPlane::new(yaw);
            let region = RegionPos { x: 3, z: -2 };
            let inside = plane.to_plane([1800.0, 64.0, -700.0]);
            let at = inside.map(|v| (v / 512.0).floor() as i32);
            assert!(plane.shows(key(at[0], at[1]), 0.0, region, -64, 128));
            assert!(!plane.shows(key(at[0] + 8, at[1]), 0.0, region, -64, 128));
            assert!(!plane.shows(key(at[0], at[1] + 8), 0.0, region, -64, 128));
        }
    }

    #[test]
    fn a_region_near_a_tile_lights_it_with_and_without_shadows() {
        let plane = IsoPlane::new(45.0);
        let p = plane.to_plane([256.0, 64.0, 256.0]);
        let at = p.map(|v| (v / 512.0).floor() as i32);
        let tile = key(at[0], at[1]);
        for shadow in [[0.0, 0.0], [100.0, 0.0]] {
            let lights = |x| plane.lights(tile, 0.0, RegionPos { x, z: 0 }, (64, 70), shadow);
            assert!(lights(0), "{shadow:?}");
            assert!(!lights(9), "{shadow:?}");
        }
    }

    #[test]
    fn a_low_sun_reaches_further_than_noon() {
        assert_eq!(shadow_reach([0.0, 1.0, 0.0], 320), [0.0; 2]);
        assert_eq!(shadow_reach([1.0, -0.5, 0.0], 320), [0.0; 2]);
        assert_eq!(shadow_reach([0.6, 0.8, 0.0], 320), [128.0, 0.0]);
        let low = shadow_reach([0.0, 0.1, -1.0], 100);
        assert_eq!(low, [0.0, -128.0]);
    }
}
