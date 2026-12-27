//! A picture of a whole view at any angle, from the regions on the card that hold all sides: the
//! frames of the view while it swings from one side to the next.

use std::time::{Duration, Instant};

use map::TileKey;
use world::RegionPos;

use super::IsoTiles;
use super::draw::COVER;
use crate::Error;
use crate::iso_plane::IsoPlane;

/// Regions along one side of the card's table.
const TABLE: i32 = 32;

/// A view of the isometric plane, at any angle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IsoView {
    /// The degrees it looks from.
    pub yaw: f64,
    /// Its left and top edge on the plane, in pixels.
    pub origin: [f64; 2],
    /// Its size in pixels.
    pub size: [u32; 2],
    /// The scale, in pixels per block.
    pub pixels_per_block: f64,
}

impl IsoView {
    /// The same part of the plane with half the pixels along each side; an odd size reaches half
    /// a pixel of the result over the edge.
    pub fn halved(&self) -> IsoView {
        IsoView {
            yaw: self.yaw,
            origin: self.origin.map(|o| o / 2.0),
            size: self.size.map(|s| s.div_ceil(2)),
            pixels_per_block: self.pixels_per_block / 2.0,
        }
    }
}

impl IsoTiles {
    /// Whether every region that shows in `view`, which looks from a side, is on the card with
    /// all sides, so that the view can be left for another angle.
    pub fn view_complete(&self, view: &IsoView) -> bool {
        if self.ceiling.is_some() {
            return false;
        }
        let plane = IsoPlane::new(view.yaw);
        let area: [f64; 4] = std::array::from_fn(|k| {
            (view.origin[k % 2] + f64::from(view.size[k % 2]) * (k / 2) as f64)
                / view.pixels_per_block
        });
        let (min_y, max_y) = self.heights;
        self.existing.iter().all(|&r| {
            let top = self.scene.known.get(&r).map_or(max_y, |k| k.top);
            !plane.sees(area, r, min_y, top.min(self.roof())) || self.scene.complete_at(r)
        })
    }

    /// An image of `size` for [`IsoTiles::draw_view`].
    pub fn view_image(&self, size: [u32; 2]) -> Result<gpu::ViewImage, Error> {
        gpu::ViewImage::new(&self.scene.scene, size).map_err(Error::Other)
    }

    /// Draws all of `view` into `image` with one ray per pixel, in the light of the tiles. Only
    /// regions that hold all sides show; the others are sky. Returns the seconds the card took.
    pub fn draw_view(&mut self, image: &mut gpu::ViewImage, view: &IsoView) -> Result<f64, Error> {
        let plane = IsoPlane::new(view.yaw);
        let mut shown: Vec<RegionPos> = self.scene.complete_regions().collect();
        // The table's corner: that of the regions, or around the view when they are too many.
        let middle: [f64; 2] = std::array::from_fn(|k| {
            (view.origin[k] + f64::from(view.size[k]) / 2.0) / view.pixels_per_block
        });
        let [x, _, z] = plane.at_height(middle, f64::from(self.heights.0));
        let around = [x, z].map(|b| (b / iso::REGION_SIDE as f64).floor() as i32);
        let least = [
            shown.iter().map(|r| r.x).min().unwrap_or(0),
            shown.iter().map(|r| r.z).min().unwrap_or(0),
        ];
        let most = [
            shown.iter().map(|r| r.x).max().unwrap_or(0),
            shown.iter().map(|r| r.z).max().unwrap_or(0),
        ];
        let origin: [i32; 2] = std::array::from_fn(|k| {
            if most[k] - least[k] < TABLE {
                least[k]
            } else {
                around[k] - TABLE / 2
            }
        });
        let inside = |p: i32, k: usize| (0..TABLE).contains(&(p - origin[k]));
        shown.retain(|r| inside(r.x, 0) && inside(r.z, 1));
        let top = shown
            .iter()
            .filter_map(|r| self.scene.known.get(r))
            .map(|k| k.top)
            .max()
            .unwrap_or(self.heights.0)
            .min(self.roof());
        let places: Vec<[i32; 2]> = shown.iter().map(|r| [r.x, r.z]).collect();
        self.scene.scene.show(origin, &places);
        // At an angle between two sides, bricks that none of the four sees show. A ceiling at the
        // highest block cuts nothing and has their covers shown grey, not black.
        let highest = self.heights.1 - 1;
        self.scene.scene.set_ceiling(Some((highest, COVER)));
        let camera = plane.view_camera(view, f64::from(top));
        let camera = gpu::CameraParams::on_plane(&camera, self.scene.scene.corner(), top)
            .map_err(Error::Other)?;
        let light = self.light();
        let painter = self.painter()?;
        let scene = &self.scene.scene;
        let taken = if self.flat {
            image.draw_flat(scene, &camera)
        } else if let Some(painter) = &painter {
            image.draw_fancy(scene, painter, &camera, &light, &Self::look())
        } else {
            image.draw_quick(scene, &camera, &light)
        };
        taken.map_err(Error::Other)
    }

    /// Starts loading the regions of the tiles `wanted` without drawing or taking any: what is on
    /// the card stays there until the next step.
    pub fn prepare(&mut self, wanted: &[TileKey]) {
        let (leaves, _) = self.want(wanted);
        let needs = self.plan(&leaves);
        self.scene.complete = false;
        let (wanted, lit) = self.requests(&needs);
        self.loader.want(wanted, false, true, lit);
    }

    /// Takes onto the card what has been loaded for the tiles `wanted`, for about `for_how_long`
    /// at most: the threads that load stop when nobody takes their regions.
    pub fn take_in(&mut self, wanted: &[TileKey], for_how_long: Duration) -> Result<(), Error> {
        let deadline = Instant::now() + for_how_long;
        let (leaves, _) = self.want(wanted);
        let needs = self.plan(&leaves);
        let ranks = self.ranks(&needs);
        let mut taken = false;
        while Instant::now() < deadline && self.receive(Duration::ZERO, &needs, &ranks)? {
            taken = true;
        }
        if taken {
            let needs = self.plan(&leaves);
            let (wanted, lit) = self.requests(&needs);
            self.loader.want(wanted, false, true, lit);
        }
        Ok(())
    }
}
