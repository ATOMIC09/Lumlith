//! Saving the isometric view as one picture: the sizes offered and the time they take, from
//! what the view has measured.

use std::collections::HashMap;
use std::path::Path;

use map::MapLevel;
use project::{IsoGround, IsoPace, IsoPlanned};
use world::{ChunkPos, RegionPos};

use super::IsoScreen;
use crate::column;
use crate::iso_worker::{IsoOf, REGION_FILES};
use crate::map_save::{ISO_REST, ISO_STEP, SCALES, Size};

/// The height the tallest land is taken to reach for the sizes of a whole dimension; the
/// picture itself ends at the highest block there is.
const USUAL_TOP: i32 = 128;
/// What the view does not measure and a saving takes anyway, in seconds: once for setting it up,
/// and for each region packing it and putting it on the card. Measured on worlds of 4 to 179
/// regions.
const START: f64 = 7.0;
const PER_REGION: f64 = 0.06;
/// The most sizes of one group.
const MOST: usize = 3;

/// A size the view can be saved at.
pub struct Offer {
    pub size: Size,
    /// The pixels of the plane at that scale; `None` for all of the land.
    pub area: Option<[i64; 4]>,
    /// About how long it takes.
    pub seconds: Option<f64>,
}

/// What the makers have measured, the time per tile for each look apart.
#[derive(Default)]
pub struct Paces {
    tiles: [Option<f64>; 5],
    regions: IsoPace,
}

impl Paces {
    fn take(&mut self, look: usize, pace: IsoPace) {
        self.tiles[look] = pace.tile.or(self.tiles[look]);
        let r = &mut self.regions;
        r.scan = pace.scan.or(r.scan);
        r.read = pace.read.or(r.read);
        r.lit = pace.lit.or(r.lit);
    }

    fn of(&self, look: usize) -> IsoPace {
        IsoPace {
            tile: self.tiles[look],
            ..self.regions
        }
    }
}

/// The place of the look of `of` in [`Paces::tiles`].
fn look(of: IsoOf) -> usize {
    match of {
        _ if of.flat => 0,
        _ if of.fancy => 1,
        _ if of.vibrant && of.samples > 0 => 4,
        _ if of.samples > 0 => 2,
        _ => 3,
    }
}

/// "About 4 min" for a number of seconds.
pub fn time_words(seconds: f64) -> String {
    format!("About {}", duration_words(seconds))
}

/// "4 min" for a number of seconds.
pub fn duration_words(seconds: f64) -> String {
    let seconds = seconds.round().max(1.0);
    let (number, unit) = if seconds < 60.0 {
        (seconds, "s")
    } else if seconds < 5400.0 {
        ((seconds / 60.0).round(), "min")
    } else {
        ((seconds / 3600.0).round(), "h")
    };
    format!("{number} {unit}")
}

/// Pixels of the plane at `from`, as `[u0, v0, u1, v1]`, at the scale `to`: all that they touch.
fn rescale([u0, v0, u1, v1]: [i64; 4], from: MapLevel, to: MapLevel) -> [i64; 4] {
    // Both are powers of two, so the factor is exact.
    let scale = |l: MapLevel| l.pixels_per_block() as f64 / l.blocks_per_pixel() as f64;
    let factor = scale(to) / scale(from);
    let low = |v: i64| (v as f64 * factor).floor() as i64;
    let high = |v: i64| (v as f64 * factor).ceil() as i64;
    [low(u0), low(v0), high(u1), high(v1)]
}

/// The sharpest [`MOST`] scales whose planned picture is drawn, with it.
fn fitting(
    mut planned: impl FnMut(MapLevel) -> Option<IsoPlanned>,
    levels: impl Iterator<Item = MapLevel>,
) -> Vec<(Size, IsoPlanned)> {
    levels
        .filter_map(|level| {
            let planned = planned(level)?;
            let [w, h] = project::iso_picture_pixels(planned.area);
            let pixels = w.checked_mul(h)?;
            (pixels > 0 && pixels <= project::MAX_PIXELS).then(|| {
                let pixels = [w as u32, h as u32];
                (Size { level, pixels }, planned)
            })
        })
        .take(MOST)
        .collect()
}

fn levels() -> impl Iterator<Item = MapLevel> {
    SCALES
        .into_iter()
        .map(|(n, p)| MapLevel::new(n, p).expect("a scale of the map"))
}

/// The sizes of all the land of `chunks` seen from `yaw`, told for land between `heights`.
/// Only those are offered that are drawn also when land goes up to `roof`, as the picture then
/// ends higher than told.
fn whole_sizes(
    yaw: f64,
    (low, high): (i32, i32),
    roof: i32,
    ground: &IsoGround,
) -> Vec<(Size, IsoPlanned)> {
    let planned = |level, top| project::iso_planned(yaw, level, (low, top), ground, None);
    let drawn = levels().filter(|&level| {
        planned(level, roof.max(high)).is_some_and(|p| {
            let [w, h] = project::iso_picture_pixels(p.area);
            w.checked_mul(h).is_some_and(|n| n <= project::MAX_PIXELS)
        })
    });
    fitting(|level| planned(level, high), drawn)
}

/// The sizes of the part in view, the pixels `seen` at the level `shown`, that are sharper than
/// the screen.
fn view_sizes(
    yaw: f64,
    heights: (i32, i32),
    ground: &IsoGround,
    shown: MapLevel,
    seen: [i64; 4],
) -> Vec<(Size, IsoPlanned)> {
    let sharper = |l: MapLevel| {
        l.pixels_per_block() * shown.blocks_per_pixel()
            > shown.pixels_per_block() * l.blocks_per_pixel()
    };
    let planned = |level| {
        let area = rescale(seen, shown, level);
        // Too large ones are not worth the planning.
        let [w, h] = project::iso_picture_pixels(area);
        let fits = w.checked_mul(h).is_some_and(|p| p <= project::MAX_PIXELS);
        fits.then(|| project::iso_planned(yaw, level, heights, ground, Some(area)))?
    };
    fitting(planned, levels().filter(|&l| sharper(l)))
}

impl IsoScreen {
    /// Takes over what a maker has measured while drawing `of`.
    pub(super) fn measured(&mut self, of: IsoOf, pace: IsoPace) {
        // The quick pictures under a ceiling are not what a saving draws.
        if of.ceiling.is_none() {
            self.paces.take(look(of), pace);
        }
    }

    /// What a saving would show: the picture on screen.
    pub fn save_of(&self) -> Option<IsoOf> {
        self.of.filter(|_| self.view.is_some())
    }

    /// The sizes of the part in view and of all the land of `chunks`, with the time each takes
    /// where it is known; `cache` is the world's.
    pub fn save_sizes(
        &self,
        chunks: &[ChunkPos],
        cache: Option<&Path>,
    ) -> (Vec<Offer>, Vec<Offer>) {
        let (Some(of), Some(view)) = (self.save_of(), &self.view) else {
            return Default::default();
        };
        let (low, high) = column::range(of.dim());
        let top = of.cut.map_or(high + 1, |y| y.saturating_add(1));
        let roof = top.min(high + 1).max(low + 1);
        let heights = (low, roof.min(USUAL_TOP).max(low + 1));
        let yaw = f64::from(of.yaw);
        let [x, z] = view.origin();
        let [w, h] = view.size();
        let seen = [x, z, x + i64::from(w), z + i64::from(h)];
        let cache = cache.map(|c| c.join(REGION_FILES));
        // Each region's files are looked for once, however many sizes show it.
        let mut files: HashMap<RegionPos, [u64; 2]> = HashMap::new();
        let mut offer = |whole: bool, (size, planned): (Size, IsoPlanned)| {
            let mut kept = [0; 2];
            if let Some(dir) = cache.as_deref() {
                for &region in &planned.regions {
                    let found = *files.entry(region).or_insert_with(|| {
                        project::iso_regions_kept(dir, of.dim(), of.cut, &[region])
                    });
                    kept = [kept[0] + found[0], kept[1] + found[1]];
                }
            }
            let mut pace = self.paces.of(look(of));
            // The view's time is one of drawing without a stop; a saving rests between.
            let rests = 1.0 + ISO_REST.as_secs_f64() / ISO_STEP.as_secs_f64();
            pace.tile = pace.tile.map(|s| s * rests);
            let rest = START + PER_REGION * planned.regions.len() as f64;
            let seconds = project::iso_seconds(pace, &planned, kept, of.fancy).map(|s| s + rest);
            Offer {
                size,
                area: (!whole).then_some(planned.area),
                seconds,
            }
        };
        let ground = IsoGround::new(chunks);
        let in_view = view_sizes(yaw, heights, &ground, view.level(), seen);
        let whole = whole_sizes(yaw, heights, roof, &ground);
        let in_view: Vec<Offer> = in_view.into_iter().map(|s| offer(false, s)).collect();
        let whole = whole.into_iter().map(|s| offer(true, s)).collect();
        (in_view, whole)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scales(sizes: &[(Size, IsoPlanned)]) -> Vec<(usize, usize)> {
        let level = |s: &(Size, IsoPlanned)| s.0.level;
        sizes
            .iter()
            .map(|s| (level(s).blocks_per_pixel(), level(s).pixels_per_block()))
            .collect()
    }

    fn square(side: i32) -> IsoGround {
        let chunks: Vec<ChunkPos> = (0..side)
            .flat_map(|z| (0..side).map(move |x| ChunkPos { x, z }))
            .collect();
        IsoGround::new(&chunks)
    }

    #[test]
    fn three_sizes_of_the_whole_and_of_the_view_that_fit() {
        let heights = (-64, 128);
        let whole = whole_sizes(45.0, heights, 320, &square(4));
        assert_eq!(scales(&whole), [(1, 16), (1, 4), (1, 1)]);
        // 3200 blocks: 4525 pixels across at 1 per block, too many at 16 and 4.
        let whole = whole_sizes(45.0, heights, 320, &square(200));
        assert_eq!(scales(&whole), [(1, 4), (1, 1), (2, 1)]);
        assert!(whole.iter().all(|s| {
            let [w, h] = s.0.pixels;
            u64::from(w) * u64::from(h) <= project::MAX_PIXELS
        }));

        // A screen of 1600 x 900 at 1 pixel per block: sharper ones only.
        let shown = MapLevel::ONE;
        let [u, v] = project::IsoPlane::new(45.0)
            .to_plane([1600.0, 64.0, 1600.0])
            .map(|c| c as i64);
        let seen = [u - 800, v - 450, u + 800, v + 450];
        let view = view_sizes(45.0, heights, &square(200), shown, seen);
        assert_eq!(scales(&view), [(1, 16), (1, 4)]);
        assert_eq!(view[1].0.pixels, [6400, 3600]);
        assert_eq!(view[1].1.area, seen.map(|p| p * 4));
        let closest = MapLevel::new(1, 16).unwrap();
        assert!(view_sizes(45.0, heights, &square(4), closest, seen).is_empty());
    }

    #[test]
    fn a_part_keeps_its_pixels_at_a_sharper_scale() {
        let far = MapLevel::new(4, 1).unwrap();
        let near = MapLevel::new(1, 4).unwrap();
        assert_eq!(rescale([-3, 5, 10, 9], far, near), [-48, 80, 160, 144]);
        assert_eq!(rescale([-3, 5, 10, 9], near, far), [-1, 0, 1, 1]);
    }

    #[test]
    fn a_time_is_told_in_words() {
        assert_eq!(time_words(0.2), "About 1 s");
        assert_eq!(time_words(59.0), "About 59 s");
        assert_eq!(time_words(230.0), "About 4 min");
        assert_eq!(time_words(9000.0), "About 3 h");
    }
}
