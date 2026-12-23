//! The map while "Hide above" is being changed: where the pictures of a height that has already
//! moved on go, how long each height takes to the screen, and what the worker is asked to keep.

use std::time::{Duration, Instant};

use eframe::egui;
use map::TileKey;

use super::MapScreen;
use crate::column::Keep;
use crate::map_worker::{MapOf, Want};
use crate::opened::Tab;

/// The most changed heights remembered until their pictures come.
const WAITING: usize = 1000;

/// What the screen holds for following the height.
#[derive(Default)]
pub struct Follow {
    /// While the height is being changed, the map it was changed from: its pictures stay.
    pub start: Option<MapOf>,
    /// How long the blocks of the view are still kept.
    pub keep: Keep,
    /// Blocks are still being read to be kept.
    pub building: bool,
    /// The regions some tile shows nothing of, as last told while the height moved.
    pub undrawn: usize,
    /// The changed heights not yet on screen, with the time of each change.
    changed: Vec<(Option<i32>, Instant)>,
    /// The heights that reached the screen since last asked, with how long each took.
    shown: Vec<(Option<i32>, Duration)>,
}

impl Follow {
    /// Notes a changed height.
    pub fn changed(&mut self, cut: Option<i32>) {
        if self.changed.len() == WAITING {
            self.changed.remove(0);
        }
        self.changed.push((cut, Instant::now()));
    }

    /// Notes that the picture of a height is on screen; older changes are not waited for.
    pub fn reached(&mut self, cut: Option<i32>) {
        if let Some(at) = self.changed.iter().position(|c| c.0 == cut) {
            self.shown.push((cut, self.changed[at].1.elapsed()));
            self.changed.drain(..=at);
        }
    }

    /// The heights that reached the screen since the last call.
    pub fn take_shown(&mut self) -> Vec<(Option<i32>, Duration)> {
        std::mem::take(&mut self.shown)
    }

    /// Ends the following, for another tab or dimension; true when blocks were kept.
    pub fn end(&mut self) -> bool {
        self.start = None;
        self.building = false;
        self.undrawn = 0;
        self.changed.clear();
        self.keep.drop_all()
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
        self.follow.take_shown()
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
        let keep = self.follow.keep.left(now).map(|left| {
            // To give the memory back when nothing else happens.
            ctx.request_repaint_after_secs(left as f32 + 0.01);
            view
        });
        let want = Want {
            of: self.of,
            tiles,
            dragging: self.cut.changing(),
            keep,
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
        };
        assert_eq!(home(nether, of(5), start), Some((nether, true)));
    }

    #[test]
    fn a_height_is_timed_once_and_older_ones_are_dropped() {
        let mut follow = Follow::default();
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
