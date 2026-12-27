//! The flight of the view to a place that was found: out, over and in, in one movement.
//!
//! The height, the logarithm of the scale, goes out, holds and comes in, and the middle moves in
//! proportion to 1 / scale, so that the picture goes by evenly however far out it is. Where that
//! would be too fast to look at, the old picture fades into the target's instead.

use map::{MapLevel, TileKey};

use super::{MapView, Motion, Shown, scale};
use crate::script;

// The times and limits of a flight, all of them here.

/// How long a near flight takes, in seconds: from the shortest way to the longest. One that
/// would be faster than the limits below takes longer.
const NEAR: [f64; 2] = [0.35, 0.45];
/// The same for a far flight; no flight takes longer than the second.
const FAR: [f64; 2] = [1.1, 1.5];
/// How long the fade takes, in seconds.
const FADE: f64 = 0.35;
/// The most views the picture runs by in a second.
const MOST_PAN: f64 = 2.6;
/// The most zoom levels gone through in a second.
const MOST_ZOOM: f64 = 2.6;
/// The most levels a flight goes farther out than the wider of its ends.
const MOST_OUT: f64 = 1.5;
/// The share of the time the pan takes to get up to speed, and the same to stop.
const PAN_RAMP: f64 = 0.3;
/// The same for the zoom, of the part of the time it goes out, or in.
const ZOOM_RAMP: f64 = 0.3;
/// The share of the time the height is held between going out and coming in.
const HOLD: f64 = 0.15;
/// Views between the middles up to which a target is near: at most one view beside this one.
const NEAR_VIEWS: f64 = 1.5;
/// How far from the middle, in views, both ends may be halfway through a far flight.
const HELD_IN: f64 = 0.4;

/// The steps the way of the middle is summed in.
const STEPS: u32 = 64;
/// The most coarse tiles asked for to cover the way.
const WAY_TILES: usize = 6;
/// The farthest zoom level.
const FARTHEST: MapLevel = MapLevel::ALL[MapLevel::ALL.len() - 1];

/// A running flight.
#[derive(Debug, Clone, Copy)]
pub(super) struct Flight {
    /// Pixels per block and the block in the middle where it began.
    from: (f64, [f64; 2]),
    /// The same of the resting view it ends at.
    to: (f64, [f64; 2]),
    /// How many levels it goes farther out than the wider end.
    out: f64,
    far: bool,
    /// It fades from the one picture to the other and does not move.
    fade: bool,
    seconds: f64,
    begun: f64,
}

/// From 0 to 1 as `t` does, starting and ending at rest, the speed changing evenly: it gets up
/// to speed in the share `ramp` of the time and stops in the same.
fn soft(t: f64, ramp: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    // The way gone while the speed rises as 3x^2 - 2x^3.
    let risen = |x: f64| ramp * x * x * x * (1.0 - x / 2.0) / (1.0 - ramp);
    if t < ramp {
        risen(t / ramp)
    } else if t > 1.0 - ramp {
        1.0 - risen((1.0 - t) / ramp)
    } else {
        (t - ramp / 2.0) / (1.0 - ramp)
    }
}

/// The speed of the pan at the share `t` of the time, as a share of its highest.
fn pan_speed(t: f64) -> f64 {
    let x = (t.min(1.0 - t) / PAN_RAMP).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl Flight {
    /// The flight between two views of `size`.
    fn new(from: (f64, [f64; 2]), to: (f64, [f64; 2]), size: [u32; 2], begun: f64) -> Flight {
        let wider = from.0.min(to.0);
        // The way in views at the wider of the two zooms.
        let views = [0, 1]
            .map(|i| (to.1[i] - from.1[i]).abs() * wider / f64::from(size[i].max(1)))
            .into_iter()
            .fold(0.0, f64::max);
        let levels = (to.0 / from.0).log2().abs();
        let far = views > NEAR_VIEWS || levels > 1.0 + 1e-9;
        let mut flight = Flight {
            from,
            to,
            out: 0.0,
            far,
            fade: false,
            seconds: 0.0,
            begun,
        };
        if far {
            flight.out = flight.needed_out(size);
        }
        let [least, most] = if far { FAR } else { NEAR };
        let long = if far {
            (views / NEAR_VIEWS).max(1.0).ln() / 4f64.ln()
        } else {
            views / NEAR_VIEWS
        };
        let needed = flight.pan_time(size).max(flight.zoom_time());
        if needed > FAR[1] {
            flight.fade = true;
            flight.seconds = FADE;
        } else {
            flight.seconds = (least + (most - least) * long.min(1.0)).max(needed);
        }
        flight
    }

    /// The levels to go out so that both ends are on screen halfway, as far as the limits and
    /// the farthest level allow.
    fn needed_out(mut self, size: [u32; 2]) -> f64 {
        let shows_both = |f: &Flight| {
            let s = f.scale_at(0.5);
            let middle = f.centre_at(0.5);
            [0, 1].into_iter().all(|i| {
                let beside = (f.from.1[i] - middle[i])
                    .abs()
                    .max((f.to.1[i] - middle[i]).abs());
                beside * s <= HELD_IN * f64::from(size[i])
            })
        };
        if shows_both(&self) {
            return 0.0;
        }
        let levels = (self.to.0 / self.from.0).log2().abs();
        // What the zoom can do in the longest flight, out and back.
        let in_time = (MOST_ZOOM * FAR[1] * (1.0 - HOLD) * (1.0 - ZOOM_RAMP) - levels) / 2.0;
        let farthest = (self.from.0.min(self.to.0) / scale(FARTHEST)).log2();
        let most = MOST_OUT.min(in_time).min(farthest).max(0.0);
        let (mut low, mut high) = (0.0, most);
        for _ in 0..30 {
            self.out = (low + high) / 2.0;
            if shows_both(&self) {
                high = self.out;
            } else {
                low = self.out;
            }
        }
        high
    }

    /// The levels it zooms out and then in.
    fn zooms(&self) -> [f64; 2] {
        let (a, b) = (self.from.0.log2(), self.to.0.log2());
        let farthest = a.min(b) - self.out;
        [a - farthest, b - farthest]
    }

    /// The share of the time the height is held, where it goes out and comes in.
    fn hold(&self) -> f64 {
        if self.zooms().into_iter().all(|z| z > 1e-9) {
            HOLD
        } else {
            0.0
        }
    }

    /// The shortest time in which the zoom keeps to its limit.
    fn zoom_time(&self) -> f64 {
        let [out, back] = self.zooms();
        (out + back) / (MOST_ZOOM * (1.0 - self.hold()) * (1.0 - ZOOM_RAMP))
    }

    /// The shortest time in which the pan keeps to its limit.
    fn pan_time(&self, size: [u32; 2]) -> f64 {
        let views = [0, 1].map(|i| (self.to.1[i] - self.from.1[i]) / f64::from(size[i].max(1)));
        views[0].hypot(views[1]) / (self.way_to(1.0) * MOST_PAN)
    }

    /// The scale at the share `t` of the time: out, held, in, the time of each by its levels.
    fn scale_at(&self, t: f64) -> f64 {
        let [out, back] = self.zooms();
        let farthest = self.from.0.log2() - out;
        if out + back < 1e-9 {
            return self.from.0;
        }
        let moving = 1.0 - self.hold();
        let first = moving * out / (out + back);
        let second = moving * back / (out + back);
        let level = if t < first {
            self.from.0.log2() - out * soft(t / first, ZOOM_RAMP)
        } else if t > 1.0 - second {
            farthest + back * soft((t - (1.0 - second)) / second, ZOOM_RAMP)
        } else {
            farthest
        };
        level.exp2()
    }

    /// The way of the middle up to the share `t` of the time, in blocks at full speed.
    fn way_to(&self, t: f64) -> f64 {
        let step = t / f64::from(STEPS);
        (0..STEPS)
            .map(|i| {
                let at = (f64::from(i) + 0.5) * step;
                step * pan_speed(at) / self.scale_at(at)
            })
            .sum()
    }

    /// The block in the middle at the share `t` of the time.
    fn centre_at(&self, t: f64) -> [f64; 2] {
        let share = self.way_to(t) / self.way_to(1.0);
        [0, 1].map(|i| self.from.1[i] + (self.to.1[i] - self.from.1[i]) * share)
    }

    /// The share of the time gone by at `now`; `None` once it is over. A script may hold it.
    pub(super) fn share(&self, now: f64) -> Option<f64> {
        let t = (now - self.begun) / self.seconds;
        script::flight_held().or((t < 1.0).then_some(t.max(0.0)))
    }

    /// What a view of `size` shows at the share `t` of the time.
    pub(super) fn shown(&self, t: f64, size: [u32; 2]) -> Shown {
        let (scale, centre) = if !self.fade {
            (self.scale_at(t), self.centre_at(t))
        } else if t < 0.5 {
            self.from
        } else {
            self.to
        };
        Shown {
            scale,
            corner: [0, 1].map(|i| centre[i] - f64::from(size[i]) / 2.0 / scale),
        }
    }
}

/// The level whose scale is nearest to `pixels` per block.
fn nearest_level(pixels: f64) -> MapLevel {
    let far = |l: MapLevel| (scale(l) / pixels).ln().abs();
    let all = MapLevel::ALL.into_iter();
    all.min_by(|&a, &b| far(a).total_cmp(&far(b)))
        .unwrap_or(MapLevel::ONE)
}

impl MapView {
    /// Goes to the point in blocks at `level`, in one movement from what is shown.
    pub fn fly_to(&mut self, level: MapLevel, centre: [f64; 2], now: f64) {
        let shown = self.shown(now);
        let middle = self.size.map(|n| f64::from(n) / 2.0);
        let from = (shown.scale, shown.block(middle));
        self.level = level;
        self.centre_on(centre);
        let to = (scale(level), self.centre());
        let moves = (from.0 - to.0).abs() > 1e-9
            || [0, 1]
                .into_iter()
                .any(|i| (from.1[i] - to.1[i]).abs() * to.0 >= 0.5);
        if moves && !self.size.contains(&0) {
            self.motion = Some(Motion::Flight(Flight::new(from, to, self.size, now)));
        }
    }

    /// Forgets a flight that is over, so that a script's hold cannot bring it back.
    pub fn settle(&mut self, now: f64) {
        if matches!(self.motion, Some(Motion::Flight(_))) && !self.moving(now) {
            self.motion = None;
        }
    }

    /// Ends a flight where it is: the view glides to the nearest level about the middle shown.
    pub fn halt(&mut self, now: f64) {
        if !matches!(self.motion, Some(Motion::Flight(_))) || !self.moving(now) {
            return;
        }
        let shown = self.shown(now);
        let at = self.size.map(|n| f64::from(n) / 2.0);
        let anchor = shown.block(at);
        self.level = nearest_level(shown.scale);
        self.centre_on(anchor);
        self.glide(shown.scale, anchor, at, now);
    }

    /// How much of the picture is hidden at `now`, 0 to 1: a fade takes the old picture out and
    /// the target's in.
    pub fn veil(&self, now: f64) -> f64 {
        match self.motion {
            Some(Motion::Flight(f)) if f.fade => {
                f.share(now).map_or(0.0, |t| 1.0 - (2.0 * t - 1.0).abs())
            }
            _ => 0.0,
        }
    }

    /// The level nearest to what a flight shows; otherwise the view's.
    pub fn shown_level(&self, now: f64) -> MapLevel {
        match self.motion {
            Some(Motion::Flight(_)) if self.moving(now) => nearest_level(self.shown(now).scale),
            _ => self.level,
        }
    }

    /// The few coarse tiles that cover the way of a far flight while it runs.
    pub fn way(&self, now: f64) -> Vec<TileKey> {
        let Some(Motion::Flight(flight)) = self.motion else {
            return Vec::new();
        };
        if !flight.far || flight.fade || !self.moving(now) {
            return Vec::new();
        }
        let views = [0.0, 0.5, 1.0].map(|t| flight.shown(t, self.size));
        let mut area = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for view in views {
            let corners = [[0.0, 0.0], self.size.map(f64::from)].map(|at| view.block(at));
            for i in 0..2 {
                area[i] = area[i].min(corners[0][i].floor() as i32);
                area[i + 2] = area[i + 2].max(corners[1][i].ceil() as i32);
            }
        }
        let out = views[1].scale.min(views[0].scale).min(views[2].scale);
        // Coarser than the target's own, and no finer than what is shown farthest out.
        MapLevel::ALL
            .into_iter()
            .filter(|&l| scale(l) < scale(self.level) && scale(l) <= out * 1.01)
            .chain([FARTHEST])
            .filter(|&l| scale(l) < scale(self.level))
            .find_map(|l| {
                // Counted first: a very long way would be millions of tiles.
                let side = map::TILE_PIXELS as f64 / scale(l);
                let count = (f64::from(area[2].saturating_sub(area[0])) / side + 2.0)
                    * (f64::from(area[3].saturating_sub(area[1])) / side + 2.0);
                (count <= 4.0 * WAY_TILES as f64)
                    .then(|| TileKey::touching(l, area))
                    .filter(|tiles| tiles.len() <= WAY_TILES)
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
