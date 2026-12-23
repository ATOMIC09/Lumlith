//! The map while "Hide above" or the light is being changed: where the pictures of a setting that
//! has already moved on go, how long each takes to the screen, and what the worker is asked to
//! keep.

use std::time::{Duration, Instant};

use eframe::egui;
use map::TileKey;

use super::MapScreen;
use crate::column::Keep;
use crate::light::{self, Light};
use crate::map_worker::{MapOf, Want};
use crate::opened::Tab;

/// The most changes remembered until their pictures come.
const WAITING: usize = 1000;
/// Seconds after a change of the light in which it still counts as being changed.
const SETTLE: f64 = 0.3;

/// The changes of one setting, timed until their pictures are on screen.
pub struct Timed<T> {
    /// The changes not yet on screen, with the time of each.
    changed: Vec<(T, Instant)>,
    /// Those that reached the screen since last asked, with how long each took.
    shown: Vec<(T, Duration)>,
}

impl<T> Default for Timed<T> {
    fn default() -> Timed<T> {
        Timed {
            changed: Vec::new(),
            shown: Vec::new(),
        }
    }
}

impl<T: Copy + PartialEq> Timed<T> {
    /// Notes a change.
    pub fn changed(&mut self, to: T) {
        if self.changed.len() == WAITING {
            self.changed.remove(0);
        }
        self.changed.push((to, Instant::now()));
    }

    /// Notes that the picture of a setting is on screen; older changes are not waited for.
    pub fn reached(&mut self, at: T) {
        if let Some(i) = self.changed.iter().position(|c| c.0 == at) {
            self.shown.push((at, self.changed[i].1.elapsed()));
            self.changed.drain(..=i);
        }
    }

    /// Those that reached the screen since the last call.
    pub fn take_shown(&mut self) -> Vec<(T, Duration)> {
        std::mem::take(&mut self.shown)
    }
}

/// What the screen holds for following the height and the light.
#[derive(Default)]
pub struct Follow {
    /// While a setting is being changed, the map it was changed from: its pictures stay.
    pub start: Option<MapOf>,
    /// How long the blocks of the view are still kept.
    pub keep: Keep,
    /// How long the regions of the view are still kept on the card.
    pub light_keep: Keep,
    /// Blocks are still being read to be kept.
    pub building: bool,
    /// The regions some tile shows nothing of, as last told while a setting changed.
    pub undrawn: usize,
    /// The light is being changed right now.
    pub lighting: bool,
    /// When the light was last changed.
    lit: Option<f64>,
    /// The changed heights, timed.
    pub heights: Timed<Option<i32>>,
    /// The changed lights, timed.
    pub lights: Timed<Light>,
}

impl Follow {
    /// Ends the following, for another tab or dimension; true when something was kept.
    pub fn end(&mut self) -> bool {
        self.start = None;
        self.building = false;
        self.undrawn = 0;
        self.lighting = false;
        self.lit = None;
        self.heights.changed.clear();
        self.lights.changed.clear();
        let blocks = self.keep.drop_all();
        self.light_keep.drop_all() || blocks
    }
}

/// Where the tiles of a step for `of` belong on a screen that is at `on` and whose height is
/// being changed from `start`: the map to put them in, and whether they are that map's own.
/// `None` when they are of no use.
pub fn home(of: MapOf, on: MapOf, start: Option<MapOf>) -> Option<(MapOf, bool)> {
    match start {
        Some(start) if of != on && of != start && of.dim == on.dim => {
            // A newer picture than the one shown, though not yet the newest.
            (on != start).then_some((on, false))
        }
        _ => Some((of, true)),
    }
}

impl MapScreen {
    /// The heights that reached the screen since the last call, with how long each took.
    pub fn take_heights(&mut self) -> Vec<(Option<i32>, Duration)> {
        self.follow.heights.take_shown()
    }

    /// How long each light that reached the screen since the last call took.
    pub fn take_lights(&mut self) -> Vec<Duration> {
        let shown = self.follow.lights.take_shown();
        shown.into_iter().map(|s| s.1).collect()
    }

    /// Takes on the light the controls have set, `held` being true while the pointer holds the
    /// sun.
    pub(super) fn light_ui(&mut self, ctx: &egui::Context, held: bool) {
        let now = ctx.input(|i| i.time);
        let light = light::current(ctx);
        if light != self.of.light {
            self.of.light = light;
            self.follow.lights.changed(light);
            self.follow.lit = Some(now);
        }
        if held || self.follow.lit.is_some_and(|at| now - at < SETTLE) {
            self.follow.lighting = true;
            self.follow.light_keep.used(now);
            ctx.request_repaint_after_secs(SETTLE as f32);
        } else {
            self.follow.lighting = false;
        }
    }

    /// Gives up the blocks kept and what the pointer was doing on the scale.
    pub(super) fn end_follow(&mut self) {
        self.cut.rest();
        if self.follow.end() {
            let want = Want {
                of: self.of,
                tiles: Vec::new(),
                dragging: false,
                keep: None,
                light_keep: None,
            };
            self.worker.want(want, self.steps);
            self.sent = None;
        }
    }

    /// Asks the worker for the unfinished `tiles` of the view, whose tiles are `view`.
    pub(super) fn ask(&mut self, ctx: &egui::Context, tiles: Vec<TileKey>, view: Vec<TileKey>) {
        let now = ctx.input(|i| i.time);
        if self.cut.used() && self.tab == Tab::Map {
            self.follow.keep.used(now);
        }
        // To give the memory back when nothing else happens.
        let kept = |keep: &mut Keep| {
            let left = keep.left(now);
            if let Some(left) = left {
                ctx.request_repaint_after_secs(left as f32 + 0.01);
            }
            left.is_some()
        };
        let light_keep = kept(&mut self.follow.light_keep).then(|| view.clone());
        let keep = kept(&mut self.follow.keep).then_some(view);
        let want = Want {
            of: self.of,
            tiles,
            dragging: self.cut.changing(),
            keep,
            light_keep,
        };
        if self.sent.as_ref() == Some(&want) {
            return;
        }
        let before = self.sent.as_ref();
        self.follow.building = want.keep.is_some()
            && (self.follow.building
                || before.is_none_or(|b| b.of != want.of || b.keep != want.keep));
        self.worker.want(want.clone(), self.steps);
        self.sent = Some(want);
    }
}

#[cfg(test)]
mod tests {
    use world::Dimension;

    use super::*;

    fn of(cut: i32) -> MapOf {
        MapOf {
            dim: Dimension::Overworld,
            cut: Some(cut),
            light: Light::default(),
        }
    }

    #[test]
    fn a_late_picture_goes_to_the_height_on_screen() {
        let start = Some(of(0));
        assert_eq!(home(of(5), of(5), start), Some((of(5), true)));
        assert_eq!(home(of(4), of(5), start), Some((of(5), false)));
        // The start's pictures are its own, and nothing else is put on them.
        assert_eq!(home(of(0), of(5), start), Some((of(0), true)));
        assert_eq!(home(of(4), of(0), start), None);
        assert_eq!(home(of(4), of(5), None), Some((of(4), true)));
        let nether = MapOf {
            dim: Dimension::Nether,
            cut: None,
            light: Light::default(),
        };
        assert_eq!(home(nether, of(5), start), Some((nether, true)));
    }

    #[test]
    fn a_height_is_timed_once_and_older_ones_are_dropped() {
        let mut follow = Timed::default();
        for cut in [1, 2, 3] {
            follow.changed(Some(cut));
        }
        follow.reached(Some(2));
        follow.reached(Some(1));
        follow.reached(Some(2));
        follow.reached(Some(3));
        let shown: Vec<_> = follow.take_shown().iter().map(|s| s.0).collect();
        assert_eq!(shown, [Some(2), Some(3)]);
    }

    #[test]
    fn the_blocks_are_kept_for_a_minute_after_the_last_use() {
        let mut keep = Keep::default();
        assert_eq!(keep.left(5.0), None);
        keep.used(10.0);
        assert_eq!(keep.left(30.0), Some(40.0));
        keep.used(50.0);
        assert_eq!(keep.left(100.0), Some(10.0));
        assert_eq!(keep.left(110.0), None);
        assert!(!keep.drop_all());
        keep.used(120.0);
        assert!(keep.drop_all());
        assert_eq!(keep.left(120.0), None);
    }
}
